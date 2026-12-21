//! The `thread` kind (M5.44) through the engine: a plate whose holes are drilled and then
//! threaded M6 × 1 plans, links and passes `ir::validate` (`toolpath.generate`); its posted
//! program cuts each hole on helical G2/G3 moves one pitch per turn, never below
//! `heights.bottom`. `job.run` verifies a drilled and threaded block against its model and the
//! M6 × 1 thread the oracle is given (oracle.md §2c) and passes; a part derived from a drawing
//! has no thread, and the run says so at `verify_part`. The strategy's errors arrive located
//! at their fields.

use crate::tests::ctx_with;
use crate::*;
use serde_json::json;

/// The plate's drawing: its outline and holes of diameter 5 at (20, 20) and (40, 20).
fn dxf() -> Vec<u8> {
    crate::corpus_tests::dxf(
        4,
        &[vec![
            (0.0, 0.0, 0.0),
            (60.0, 0.0, 0.0),
            (60.0, 40.0, 0.0),
            (0.0, 40.0, 0.0),
        ]],
        &[(20.0, 20.0, 2.5), (40.0, 20.0, 2.5)],
    )
    .into_bytes()
}

/// The plate job: holes drilled to −12 with a 5 mm drill (pecks of 3), then threaded
/// M6 × 1 right-hand down to −10 (`edit` applied last).
fn files(edit: impl Fn(&mut Value)) -> Vec<(&'static str, Vec<u8>)> {
    let dxf = dxf();
    let mut job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "threaded plate" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            {
                "id": "drill5",
                "tool": {
                    "number": 1, "name": "5 mm flat (drill size)",
                    "cutter": { "kind": "flat", "d": 5 },
                    "flute_length": 20, "shank_d": 5, "stickout": 30, "gauge_length": 70,
                    "flutes": 2, "center_cutting": true
                }
            },
            crate::commands::job::thread_tool_example()
        ],
        "parts": [{
            "id": "plate",
            "source": { "path": "part.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
        }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [60, 40, 15] } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "operations": [
                {
                    "id": "drill", "tool": "drill5",
                    "kind": { "drill": { "cycle": { "peck": { "depth": 3 } } } },
                    "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                    "heights": { "bottom": -12 }
                },
                {
                    "id": "thread", "tool": "thread-m6",
                    "kind": { "thread": { "major_d": 6, "pitch": 1 } },
                    "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 },
                    "heights": { "bottom": -10 }
                }
            ]
        }]
    });
    edit(&mut job);
    vec![
        ("j/part.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn call(files: &[(&'static str, Vec<u8>)], id: &str) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(&mut ctx, id, json!({ "path": "j/job.json" }))
}

/// The posted file of tool `t`.
fn posted(files: &[(&'static str, Vec<u8>)], t: u32) -> String {
    let ctx = ctx_with(files);
    let source = crate::load::JobSource {
        path: Some("j/job.json".into()),
        job: None,
        session: false,
    };
    let loaded = crate::load::load_job(&ctx, &source).unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (files, _) = pipeline::post(&loaded, machine, &g).unwrap();
    files
        .into_iter()
        .find(|f| f.tool == t)
        .map(|f| f.text)
        .unwrap()
}

/// The value of `word` (`Z`, `I`, …) on a G-code line.
fn word(line: &str, w: char) -> Option<f64> {
    line.split_whitespace()
        .find(|t| t.starts_with(w))
        .and_then(|t| t[1..].parse().ok())
}

#[test]
fn a_threaded_plate_plans_and_links() {
    let files = files(|_| {});
    let v = call(&files, "job.validate").unwrap();
    assert_eq!(v["value"]["operations"], json!(2), "{v:#}");
    let v = call(&files, "toolpath.generate").unwrap_or_else(|e| panic!("{e}\n{e:#?}"));
    let ops = v["value"]["operations"].as_array().unwrap();
    let thread = ops.iter().find(|o| o["op"] == json!("thread")).unwrap();
    assert_eq!(thread["chains"], json!(2), "{thread:#}");
    assert!(
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!("thread_profile")),
        "{:#}",
        v["diagnostics"]
    );
}

/// Each hole is one helix, counter-clockwise (G3) and rising for a right-hand thread cut
/// climbing, one pitch per turn, never below the bottom; each pass leaves the hole straight up
/// at feed before the retract.
#[test]
fn the_program_cuts_each_hole_on_a_rising_helix() {
    let text = posted(&files(|_| {}), 2);
    let lines: Vec<&str> = text.lines().collect();
    let arcs: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.starts_with("G3 ") || l.starts_with("G2 "))
        .collect();
    assert!(!arcs.is_empty(), "{text}");
    assert!(arcs.iter().all(|l| l.starts_with("G3 ")), "{text}");
    // The helix's arcs about the hole's axis (radius 1.4) rise one pitch per turn: track the
    // modal position to measure each arc's angle.
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    let mut helical = 0;
    for l in &lines {
        let (nx, ny, nz) = (
            word(l, 'X').unwrap_or(x),
            word(l, 'Y').unwrap_or(y),
            word(l, 'Z').unwrap_or(z),
        );
        if l.starts_with("G3") {
            let (i, j) = (word(l, 'I').unwrap_or(0.0), word(l, 'J').unwrap_or(0.0));
            if ((i * i + j * j).sqrt() - 1.4).abs() < 2e-3 {
                let (cx, cy) = (x + i, y + j);
                let a0 = pathcraft_geom::m::atan2(y - cy, x - cx);
                let a1 = pathcraft_geom::m::atan2(ny - cy, nx - cx);
                let mut da = a1 - a0;
                if da <= 0.0 {
                    da += 2.0 * std::f64::consts::PI;
                }
                let per_turn = (nz - z) / da * 2.0 * std::f64::consts::PI;
                // Within the rounding of three decimals over a quarter turn.
                assert!((per_turn - 1.0).abs() < 0.02, "{per_turn}: {l}");
                helical += 1;
            }
        }
        (x, y, z) = (nx, ny, nz);
    }
    assert!(helical >= 8, "{text}");
    // Nothing below the bottom.
    let lowest = lines
        .iter()
        .filter_map(|l| word(l, 'Z'))
        .fold(f64::INFINITY, f64::min);
    assert!(lowest >= -10.0 - 1e-6, "{lowest}\n{text}");
    // Two holes, each left at feed at or above the stock top before the rapid up (the helix
    // runs on past the open top, and its lead out ends above it).
    let mut z = 0.0;
    let mut exits = 0;
    for i in 0..lines.len().saturating_sub(1) {
        z = word(lines[i], 'Z').unwrap_or(z);
        if (lines[i].starts_with("G1") || lines[i].starts_with("G3"))
            && z >= -1e-9
            && lines[i + 1].starts_with("G0 Z")
        {
            exits += 1;
        }
    }
    assert_eq!(exits, 2, "{text}");
}

/// The lowest turn of the thread the reference derives (`pipeline::thread_specs`, architecture
/// §3 `thread`) is cut at full depth from its start: on the M6 × 1 tapped block the first move
/// about the hole's axis starts on +X on the full-depth circle with the lowest tooth's centre
/// plane on the thread's lowest groove centre (`z_lo` + P/2) and turns from there, after a
/// straight move in from the axis at the bottom.
#[test]
fn the_lowest_turn_is_cut_at_full_depth_from_the_anchor() {
    let files = m6_block_files();
    let ctx = ctx_with(&files);
    let source = crate::load::JobSource {
        path: Some("j/job.json".into()),
        job: None,
        session: false,
    };
    let loaded = crate::load::load_job(&ctx, &source).unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let specs = pipeline::thread_specs(&ctx, &loaded, g.setup_index, &g.context, &g.parts).unwrap();
    assert_eq!(specs.len(), 1);
    let spec = &specs[0];
    // The example tool: a crest flat of 0.125 and 0.6 mm of tooth beyond the neck, so the
    // lowest tooth's centre plane lies c0 = 0.0625 + 0.6 · tan 30° above the tip, and the
    // full-depth circle is D/2 + H/8 − e/t − R = 3 − 1.6 = 1.4.
    let c0 = 0.0625 + 0.6 * pathcraft_geom::m::tan(std::f64::consts::PI / 6.0);
    let full = 1.4;
    let text = posted(&files, 2);
    let lines: Vec<&str> = text.lines().collect();
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    let mut first = None;
    for (k, l) in lines.iter().enumerate() {
        let (nx, ny, nz) = (
            word(l, 'X').unwrap_or(x),
            word(l, 'Y').unwrap_or(y),
            word(l, 'Z').unwrap_or(z),
        );
        if l.starts_with("G3") || l.starts_with("G2") {
            let (i, j) = (word(l, 'I').unwrap_or(0.0), word(l, 'J').unwrap_or(0.0));
            let on_axis = (x + i - spec.axis_point[0]).abs() < 5e-3
                && (y + j - spec.axis_point[1]).abs() < 5e-3;
            if on_axis && ((i * i + j * j).sqrt() - full).abs() < 5e-3 {
                first = Some((k, x, y, z));
                break;
            }
        }
        (x, y, z) = (nx, ny, nz);
    }
    // The centres are posted with three decimals.
    let (k, x, y, z) = first.unwrap_or_else(|| panic!("no move about the axis:\n{text}"));
    // On +X of the axis, at full depth.
    assert!(
        (x - (spec.axis_point[0] + full)).abs() < 2e-3,
        "{x}: {}",
        lines[k]
    );
    assert!((y - spec.axis_point[1]).abs() < 2e-3, "{y}: {}", lines[k]);
    // The lowest tooth's centre plane on the lowest groove's centre.
    assert!(
        (z + c0 - (spec.z_lo + spec.pitch / 2.0)).abs() < 2e-3,
        "tip {z}, the thread from {}: {}",
        spec.z_lo,
        lines[k]
    );
    // Reached on a straight move in along +X at that height.
    assert!(lines[k - 1].starts_with("G1 X"), "{}", lines[k - 1]);
}

/// A part derived from a drawing has no thread to judge one against (the reference derives
/// none): the run says what it needs at the setup's `verify_part`, and writes nothing.
#[test]
fn a_thread_needs_a_verify_part() {
    let e = call(&files(|_| {}), "job.run").unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("threaded part"), "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/verify_part".into()),
            line: None,
            column: None
        }),
        "{e}"
    );
}

#[test]
fn the_strategys_errors_arrive_at_their_fields() {
    // A hole narrower than the minor diameter.
    let f = files(|j| j["setups"][0]["operations"][1]["kind"]["thread"]["major_d"] = json!(6.5));
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert_eq!(e.code, "invalid_value", "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/operations/1/geometry/select".into()),
            line: None,
            column: None
        }),
        "{e}"
    );
    // A ramp limit below the helix's lead angle.
    let f = files(|j| j["tools"][1]["tool"]["max_ramp_angle"] = json!(5));
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert_eq!(e.code, "invalid_value");
    assert!(e.message.contains("lead angle"), "{e}");
    // A pitch the multi-form tool's teeth do not match.
    let f = files(|j| {
        let c = &mut j["tools"][1]["tool"]["cutter"];
        c["teeth"] = json!(3);
        c["pitch"] = json!(1.25);
        j["tools"][1]["tool"]["flute_length"] = json!(5);
    });
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert!(e.message.contains("stand 1.25 mm apart"), "{e}");
    // A tool axis other than +Z.
    let f = files(|j| {
        j["setups"][0]["operations"][1]["tool_axis"] = json!({ "fixed": [1, 0, 0] });
    });
    let e = call(&f, "job.validate").unwrap_err();
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "unsupported_axis_mode"),
        "{:#?}",
        e.diagnostics
    );
    // The linking's leads are the operation's own.
    let f = files(|j| {
        j["setups"][0]["operations"][1]["linking"] = json!({ "lead_in": { "arc": { "r": 1 } } });
    });
    let e = call(&f, "job.validate").unwrap_err();
    assert_eq!(e.code, "invalid_job");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "unsupported" && d.message.contains("own arcs")),
        "{:#?}",
        e.diagnostics
    );
}

/// Nothing the operation cannot honour is dropped (rule 2): the allowances, a step-down and the
/// lead and ramp feeds are refused at their fields by `job.validate`; a thread top below the
/// stock top, a thread deeper than the tool's stickout and a stock top too close to `safe_z`
/// are refused by the strategy at theirs.
#[test]
fn what_a_thread_cannot_honour_is_refused_at_its_field() {
    let op = "/setups/0/operations/1";
    for (field, value) in [
        ("heights/allowance_xy", json!(0.3)),
        ("heights/allowance_z", json!(0.1)),
        ("heights/step_down", json!(0.5)),
        ("feeds/ramp", json!(200)),
        ("feeds/lead", json!(200)),
    ] {
        let (group, name) = field.split_once('/').unwrap();
        let f = files(|j| j["setups"][0]["operations"][1][group][name] = value.clone());
        let e = call(&f, "job.validate").unwrap_err();
        assert_eq!(e.code, "invalid_job", "{field}: {e}");
        let at = format!("{op}/{field}");
        assert!(
            e.diagnostics.iter().any(|d| d.code == "unsupported"
                && matches!(&d.location, Some(Location::File { pointer: Some(p), .. }) if *p == at)),
            "{field}: {:#?}",
            e.diagnostics
        );
    }
    let at = |e: &CommandError| match &e.location {
        Some(Location::File { pointer, .. }) => pointer.clone().unwrap_or_default(),
        _ => String::new(),
    };
    // A covered top: the helix would have to stop below it, which is not built.
    let f = files(|j| j["setups"][0]["operations"][1]["heights"]["top"] = json!(-4));
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert_eq!(at(&e), format!("{op}/heights/top"), "{e}");
    // Deeper than the tool's stickout: a Ø 2 shank passes the neck's end in the hole, so the
    // holder is what meets the stock.
    let f = files(|j| {
        j["tools"][1]["tool"]["shank_d"] = json!(2);
        j["tools"][1]["tool"]["stickout"] = json!(13);
        j["setups"][0]["operations"][0]["heights"]["bottom"] = json!(-16);
        j["setups"][0]["operations"][1]["heights"]["bottom"] = json!(-14);
    });
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert!(e.message.contains("stickout"), "{e}");
    assert_eq!(at(&e), format!("{op}/heights/bottom"), "{e}");
    // A safe_z less than 1 mm above the stock top, at the setup's clearance.
    let f = files(|j| {
        j["setups"][0]["clearance"] = json!({ "plane": { "safe_z": 0.5, "clearance_z": 0.5 } });
    });
    let e = call(&f, "toolpath.generate").unwrap_err();
    assert!(e.message.contains("safe_z"), "{e}");
    assert_eq!(at(&e), "/setups/0/clearance/plane/safe_z", "{e}");
}

/// A 20 × 20 × 15 block (in the job frame, from z = 0 to 15) with a blind hole of radius `r`,
/// 12 deep from the top, at (10, 10): the hole a circumscribed 256-gon with a flat floor, so
/// the mesh's bore holds the true circle.
pub(crate) fn bored_block(r: f64) -> pathcraft_mesh::Mesh {
    use pathcraft_geom::Vec3;
    use pathcraft_geom::m;
    use std::f64::consts::PI;
    let (cx, cy, top, floor) = (10.0, 10.0, 15.0, 3.0);
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let ring = |rad: Option<f64>, z: f64| -> Vec<Vec3> {
        (0..n)
            .map(|k| {
                let th = 2.0 * PI * k as f64 / n as f64;
                let (c, s) = (m::cos(th), m::sin(th));
                let t = rad.unwrap_or_else(|| 10.0 / c.abs().max(s.abs()));
                Vec3::new(cx + t * c, cy + t * s, z)
            })
            .collect()
    };
    let mut verts = Vec::new();
    verts.extend(ring(Some(rc), top));
    verts.extend(ring(Some(rc), floor));
    verts.extend(ring(None, top));
    verts.extend(ring(None, 0.0));
    verts.push(Vec3::new(cx, cy, floor));
    verts.push(Vec3::new(cx, cy, 0.0));
    let (ti, bi, to, bo, fc, bc) = (0, n, 2 * n, 3 * n, 4 * n, 4 * n + 1);
    let q = |a: usize| a as u32;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..n {
        let k1 = (k + 1) % n;
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
        tris.push([q(fc), q(bi + k), q(bi + k1)]);
        tris.push([q(bc), q(bo + k1), q(bo + k)]);
    }
    pathcraft_mesh::Mesh::new(verts, tris).unwrap()
}

/// The M6 × 1 tapped block's files: its drawing, its model and the job (see
/// [`an_m6_internal_thread_generates_posts_and_verifies`]).
pub(crate) fn m6_block_files() -> Vec<(&'static str, Vec<u8>)> {
    m6_block_files_drawn(2.46, 4.9)
}

/// The M6 × 1 tapped block with its hole drawn at radius `drawn_r` and drilled (and modelled)
/// at the diameter `drill_d`.
fn m6_block_files_drawn(drawn_r: f64, drill_d: f64) -> Vec<(&'static str, Vec<u8>)> {
    let dxf = crate::corpus_tests::dxf(
        4,
        &[vec![
            (0.0, 0.0, 0.0),
            (20.0, 0.0, 0.0),
            (20.0, 20.0, 0.0),
            (0.0, 20.0, 0.0),
        ]],
        &[(10.0, 10.0, drawn_r)],
    )
    .into_bytes();
    let stl = pathcraft_mesh::stl::write_binary(&bored_block(drill_d / 2.0));
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "M6 x 1 tapped block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            {
                "id": "drill",
                "tool": {
                    "number": 1, "name": "the hole's drill",
                    "cutter": { "kind": "flat", "d": drill_d },
                    "flute_length": 20, "shank_d": drill_d, "stickout": 30, "gauge_length": 70,
                    "flutes": 2, "center_cutting": true
                }
            },
            crate::commands::job::thread_tool_example()
        ],
        "parts": [
            {
                "id": "plate",
                "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
                "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
            },
            {
                "id": "tapped",
                "source": { "path": "tapped.stl", "sha256": sha256::hex(&stl), "format": "stl" }
            }
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [20, 20, 15] } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "verify_part": "tapped",
            "operations": [
                {
                    "id": "drill", "tool": "drill", "geometry": { "part": "plate" },
                    "kind": { "drill": { "cycle": { "peck": { "depth": 3 } } } },
                    "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                    "heights": { "bottom": -12 }
                },
                {
                    "id": "thread", "tool": "thread-m6", "geometry": { "part": "plate" },
                    "kind": { "thread": { "major_d": 6, "pitch": 1 } },
                    "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 },
                    "heights": { "bottom": -10 }
                }
            ]
        }]
    });
    vec![
        ("j/plate.dxf", dxf),
        ("j/tapped.stl", stl),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

/// M5.44 end to end: a 20 × 20 × 15 block whose 4.92 mm hole (drawn at the minor diameter,
/// 4.9175 mm) is drilled to −12 with a 4.9 mm drill and threaded M6 × 1 right-hand down to −10
/// with the single-form thread mill, climbing; `job.run` generates, posts and verifies it
/// against the drilled block (`verify_part`) and the M6 × 1 thread the oracle is given
/// (oracle.md §2c): it passes with no blocking finding (no gouge, no neck or shank contact)
/// and no leftover in the thread region (the runout band one pitch wide at the thread's bottom,
/// the end inside material, is excused, D103), and the program is written. The one case the
/// suite affords (the thread check takes seconds).
#[test]
fn an_m6_internal_thread_generates_posts_and_verifies() {
    let files = m6_block_files();
    let v = call(&files, "job.run").unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    let m = &r["metrics"];
    assert_eq!(m["max_gouge_mm"], json!(0.0), "{r:#}");
    let findings = r["findings"].as_array().unwrap();
    assert!(
        !findings.iter().any(|f| f["severity"] == json!("block")),
        "{r:#}"
    );
    for code in ["gouge", "shank_contact", "ramp_angle", "unknown_tool"] {
        assert!(
            !findings.iter().any(|f| f["code"] == json!(code)),
            "{code}: {r:#}"
        );
    }
    assert!(
        !findings
            .iter()
            .any(|f| f["code"] == json!("unexpected_leftover")),
        "{r:#}"
    );
    // Both tools' files are written, the thread mill's with its helices.
    let written = v["value"]["files"].as_array().unwrap();
    assert_eq!(written.len(), 2, "{v:#}");
    assert!(
        written[1]["text"].as_str().unwrap().contains("G3 "),
        "{}",
        written[1]["text"]
    );
}

/// Asserts that the two readings of the thread's contract (architecture §3 `thread`) agree on
/// `files`' job: the threads the reference derives from the job for the verifier
/// (`pipeline::thread_specs`) and the targets the strategy cuts to
/// (`strategy::thread::targets`), one for one in the order of their axes: the axis, size,
/// crest and deepest root diameters, pitch, hand, side, Z range and phase (modulo the pitch). Returns the threads.
fn assert_readings_agree(
    files: &[(&'static str, Vec<u8>)],
) -> Vec<pathcraft_oracle::thread::ThreadSpec> {
    let ctx = ctx_with(files);
    let source = crate::load::JobSource {
        path: Some("j/job.json".into()),
        job: None,
        session: false,
    };
    let loaded = crate::load::load_job(&ctx, &source).unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap_or_else(|e| panic!("{e}"));
    let mut specs =
        pipeline::thread_specs(&ctx, &loaded, g.setup_index, &g.context, &g.parts).unwrap();
    let job = &loaded.job;
    let (j, op, t) = job.setups[0]
        .operations
        .iter()
        .enumerate()
        .find_map(|(j, o)| match &o.kind {
            pathcraft_job::OpKind::Thread(t) => Some((j, o, t)),
            _ => None,
        })
        .unwrap();
    let bbox = |id: &str| g.parts.get(id).map(crate::load::PartGeom::bbox);
    let mut c = pathcraft_strategy::Context::from_job(job, 0, j, &bbox).unwrap();
    let part = pipeline::op_part(job, op)
        .and_then(|id| g.parts.get(id))
        .unwrap();
    c.planar = pipeline::planar_in_workpiece(part, c.wcs_origin).unwrap();
    let mut targets = pathcraft_strategy::thread::targets(t, &c).unwrap();
    specs.sort_by(|a, b| a.axis_point[0].total_cmp(&b.axis_point[0]));
    targets.sort_by(|a, b| a.point.x.total_cmp(&b.point.x));
    assert_eq!(targets.len(), specs.len());
    for (s, g) in specs.iter().zip(&targets) {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(
            close(s.axis_point[0], g.point.x) && close(s.axis_point[1], g.point.y),
            "{s:?} {g:?}"
        );
        assert_eq!(s.axis_dir, [g.axis.x, g.axis.y, g.axis.z]);
        assert!(close(s.major_d, g.major_d) && close(s.pitch, g.pitch));
        assert!(close(s.crest_d, g.crest_d), "{s:?} {g:?}");
        assert!(close(s.root_d, g.root_d), "{s:?} {g:?}");
        assert_eq!(
            s.hand,
            match g.hand {
                pathcraft_job::ThreadHand::Right => pathcraft_oracle::thread::Hand::Right,
                pathcraft_job::ThreadHand::Left => pathcraft_oracle::thread::Hand::Left,
            }
        );
        assert_eq!(
            s.kind,
            match g.side {
                pathcraft_job::ThreadSide::Internal =>
                    pathcraft_oracle::thread::ThreadKind::Internal,
                pathcraft_job::ThreadSide::External =>
                    pathcraft_oracle::thread::ThreadKind::External,
            }
        );
        assert!(
            close(s.z_lo, g.z_lo) && close(s.z_hi, g.z_hi),
            "{s:?} {g:?}"
        );
        let phase = (s.phase_z - g.phase_z).rem_euclid(g.pitch);
        assert!(phase.min(g.pitch - phase) < 1e-9, "{s:?} {g:?}");
    }
    specs
}

/// The reference and the strategy agree on the M6 × 1 tapped block's internal thread.
#[test]
fn the_reference_and_the_strategy_agree_on_the_thread() {
    let specs = assert_readings_agree(&m6_block_files());
    assert_eq!(specs.len(), 1);
    assert_eq!(
        specs[0].kind,
        pathcraft_oracle::thread::ThreadKind::Internal
    );
}

/// The reference and the strategy agree on external threads, whose phase differs from a
/// hole's by half a pitch: a 40 × 20 plate drawn with two Ø 5.99 bosses at (10, 10) and
/// (30, 10), a Ø 3 circle between them and the outline, threaded M6 × 1 left-hand, conventional,
/// on `diameters` [5.9, 6.01]. Both readings skip the Ø 3 circle (outside `diameters`) and the
/// outline (no full circle) and thread the two bosses.
#[test]
fn the_reference_and_the_strategy_agree_on_external_threads() {
    let dxf = crate::corpus_tests::dxf(
        4,
        &[vec![
            (0.0, 0.0, 0.0),
            (40.0, 0.0, 0.0),
            (40.0, 20.0, 0.0),
            (0.0, 20.0, 0.0),
        ]],
        &[(10.0, 10.0, 2.995), (20.0, 10.0, 1.5), (30.0, 10.0, 2.995)],
    )
    .into_bytes();
    // The example tool's teeth reach only 0.6 mm past its neck, too short for a boss; a
    // Ø 6.4 head on the same neck reaches 2.2 mm, its teeth 3 mm long, with a crest flat of
    // P/4, the bolt's root flat.
    let mut tool = crate::commands::job::thread_tool_example();
    tool["tool"]["cutter"]["d"] = json!(6.4);
    tool["tool"]["cutter"]["crest_flat"] = json!(0.25);
    tool["tool"]["flute_length"] = json!(3);
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "M6 x 1 bosses" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [tool],
        "parts": [{
            "id": "plate",
            "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
        }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [40, 20, 15] } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "operations": [{
                "id": "thread", "tool": "thread-m6", "geometry": { "part": "plate" },
                "kind": { "thread": {
                    "major_d": 6, "pitch": 1, "side": "external", "hand": "left",
                    "direction": "conventional", "diameters": [5.9, 6.01]
                } },
                "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 },
                "heights": { "bottom": -8 }
            }]
        }]
    });
    let files = vec![
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ];
    let specs = assert_readings_agree(&files);
    assert_eq!(specs.len(), 2, "{specs:?}");
    for s in &specs {
        assert_eq!(s.kind, pathcraft_oracle::thread::ThreadKind::External);
        assert_eq!(s.hand, pathcraft_oracle::thread::Hand::Left);
    }
}

/// M5.57 (D116): a hole drawn and drilled above `D₁` (Ø 5.2 for M6 × 1, `D₁` = 4.9175, a 6H
/// nut's minor diameter is 4.917–5.153) ends the crest at the drawn diameter in both readings,
/// and the job verifies with no gouge: the drill took the material the basic profile's crest
/// would have had.
#[test]
fn a_hole_drawn_above_the_minor_diameter_ends_the_crest_there() {
    let files = m6_block_files_drawn(2.6, 5.2);
    let specs = assert_readings_agree(&files);
    assert_eq!(specs.len(), 1);
    assert!((specs[0].crest_d - 5.2).abs() < 1e-9, "{specs:?}");
    assert_verifies(&files);
}

/// M5.57 (D116): a stud drawn below `D` (Ø 5.9 for M6 × 1; a 6g bolt's major diameter is
/// 5.794–5.974) ends the crest at the drawn diameter in both readings, and the job, a profile
/// that turns the stud out of the block and the thread around it, verifies with no gouge.
#[test]
fn a_stud_drawn_below_the_major_diameter_ends_the_crest_there() {
    let files = stud_files(2.95);
    let specs = assert_readings_agree(&files);
    assert_eq!(specs.len(), 1);
    assert_eq!(
        specs[0].kind,
        pathcraft_oracle::thread::ThreadKind::External
    );
    assert!((specs[0].crest_d - 5.9).abs() < 1e-9, "{specs:?}");
    assert_verifies(&files);
}

/// `job.run` passes on `files` with no gouge and no blocking finding.
fn assert_verifies(files: &[(&'static str, Vec<u8>)]) {
    let v = call(files, "job.run").unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
    let findings = r["findings"].as_array().unwrap();
    assert!(
        !findings
            .iter()
            .any(|f| f["severity"] == json!("block") || f["code"] == json!("gouge")),
        "{r:#}"
    );
}

/// The stud's block: 40 × 40 × 15 (z = 0 to 15) with a stud of radius `stud_r` at (20, 20) in
/// an annular groove out to `GROOVE_R`, 10 deep from the top. The stud is an inscribed 256-gon
/// (the mesh inside the true circle), the groove's outer wall a circumscribed one.
const GROOVE_R: f64 = 12.95;

pub(crate) fn grooved_block(stud_r: f64) -> pathcraft_mesh::Mesh {
    use pathcraft_geom::Vec3;
    use pathcraft_geom::m;
    use std::f64::consts::PI;
    let (cx, cy, top, floor) = (20.0, 20.0, 15.0, 5.0);
    let n = 256usize;
    let ring = |rad: Option<f64>, z: f64| -> Vec<Vec3> {
        (0..n)
            .map(|k| {
                let th = 2.0 * PI * k as f64 / n as f64;
                let (c, s) = (m::cos(th), m::sin(th));
                let t = rad.unwrap_or_else(|| 20.0 / c.abs().max(s.abs()));
                Vec3::new(cx + t * c, cy + t * s, z)
            })
            .collect()
    };
    let go = GROOVE_R / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for (r, z) in [
        (Some(stud_r), top),
        (Some(stud_r), floor),
        (Some(go), floor),
        (Some(go), top),
        (None, top),
        (None, 0.0),
    ] {
        verts.extend(ring(r, z));
    }
    verts.push(Vec3::new(cx, cy, top));
    verts.push(Vec3::new(cx, cy, 0.0));
    let (st, sb, gb, gt, ot, ob, ct, cb) = (0, n, 2 * n, 3 * n, 4 * n, 5 * n, 6 * n, 6 * n + 1);
    let q = |a: usize| a as u32;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..n {
        let k1 = (k + 1) % n;
        // The stud's top, up; its side, out.
        tris.push([q(ct), q(st + k), q(st + k1)]);
        tris.push([q(sb + k), q(sb + k1), q(st + k1)]);
        tris.push([q(sb + k), q(st + k1), q(st + k)]);
        // The groove's floor, up; its outer wall, towards the axis.
        tris.push([q(sb + k), q(gb + k), q(gb + k1)]);
        tris.push([q(sb + k), q(gb + k1), q(sb + k1)]);
        tris.push([q(gb + k), q(gt + k1), q(gb + k1)]);
        tris.push([q(gb + k), q(gt + k), q(gt + k1)]);
        // The block's top, up; its sides, out; its base, down.
        tris.push([q(gt + k), q(ot + k), q(ot + k1)]);
        tris.push([q(gt + k), q(ot + k1), q(gt + k1)]);
        tris.push([q(ob + k), q(ob + k1), q(ot + k1)]);
        tris.push([q(ob + k), q(ot + k1), q(ot + k)]);
        tris.push([q(cb), q(ob + k1), q(ob + k)]);
    }
    pathcraft_mesh::Mesh::new(verts, tris).unwrap()
}

/// A stud of radius `stud_r` turned out of a 40 × 40 × 15 block by an outside profile with a
/// Ø 10 end mill 10 deep, then threaded M6 × 1 right-hand down to −8 with a Ø 6.4 single-form
/// mill whose crest flat is the bolt's root flat (P/4); verified against [`grooved_block`].
fn stud_files(stud_r: f64) -> Vec<(&'static str, Vec<u8>)> {
    let dxf = crate::corpus_tests::dxf(4, &[], &[(20.0, 20.0, stud_r)]).into_bytes();
    let stl = pathcraft_mesh::stl::write_binary(&grooved_block(stud_r));
    let mut mill = crate::commands::job::thread_tool_example();
    mill["tool"]["cutter"]["d"] = json!(6.4);
    mill["tool"]["cutter"]["crest_flat"] = json!(0.25);
    mill["tool"]["flute_length"] = json!(3);
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "M6 x 1 stud" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            {
                "id": "flat10",
                "tool": {
                    "number": 1, "name": "10 mm flat",
                    "cutter": { "kind": "flat", "d": 10 },
                    "flute_length": 20, "shank_d": 10, "stickout": 30, "gauge_length": 70,
                    "flutes": 3, "center_cutting": true
                }
            },
            mill
        ],
        "parts": [
            {
                "id": "plate",
                "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
                "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 15]]
            },
            {
                "id": "stud",
                "source": { "path": "stud.stl", "sha256": sha256::hex(&stl), "format": "stl" }
            }
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [40, 40, 15] } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "verify_part": "stud",
            "operations": [
                {
                    "id": "turn", "tool": "flat10", "geometry": { "part": "plate" },
                    "kind": { "profile": { "side": "outside" } },
                    "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                    "heights": { "bottom": -10, "step_down": 2.5 }
                },
                {
                    "id": "thread", "tool": "thread-m6", "geometry": { "part": "plate" },
                    "kind": { "thread": { "major_d": 6, "pitch": 1, "side": "external" } },
                    "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 },
                    "heights": { "bottom": -8 }
                }
            ]
        }]
    });
    vec![
        ("j/plate.dxf", dxf),
        ("j/stud.stl", stl),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

/// `files` with the thread mill's crest flat set to `flat` (mm).
fn with_crest(files: &[(&'static str, Vec<u8>)], flat: f64) -> Vec<(&'static str, Vec<u8>)> {
    files
        .iter()
        .map(|(name, bytes)| {
            if !name.ends_with("job.json") {
                return (*name, bytes.clone());
            }
            let mut job: Value = serde_json::from_slice(bytes).unwrap();
            for t in job["tools"].as_array_mut().unwrap() {
                if t["tool"]["cutter"]["kind"] == json!("thread_mill") {
                    t["tool"]["cutter"]["crest_flat"] = json!(flat);
                }
            }
            (*name, serde_json::to_vec_pretty(&job).unwrap())
        })
        .collect()
}

/// M5.59 (D116 (c)): a partial-profile thread mill, its crest narrower than the mating root's
/// flat, cuts the root deeper than basic, within the deepest root the reference allows: in the
/// M6 × 1 hole (drawn and drilled at Ø 4.92) a crest of 0.08 mm (P/8 = 0.125) reaches past D,
/// around the Ø 5.9 stud one of 0.2 mm (P/4 = 0.25, at least P/6) below D₁. Both readings agree on the deepest root, and
/// `job.run` verifies each with no gouge.
#[test]
fn a_partial_profile_mill_cuts_within_the_deepest_root() {
    for files in [
        with_crest(&m6_block_files_drawn(2.46, 4.92), 0.08),
        with_crest(&stud_files(2.95), 0.2),
    ] {
        let specs = assert_readings_agree(&files);
        assert_eq!(specs.len(), 1);
        assert_verifies(&files);
    }
}
