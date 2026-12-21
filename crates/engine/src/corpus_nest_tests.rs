//! The M5 exit criterion on nesting (M5.20), on the corpus sheet `21-nest-sheet`: three
//! instances each of a DXF, an SVG and an STL part, placed by `job.nest` and stored in the job.
//!
//! - **No gouge in a neighbouring part.** The stored job's `job.run` passes with no gouge, and
//!   so does its program against a stricter part: the stock with every instance of every part
//!   standing (the blocks too, which no operation machines) and all the rest cut to the
//!   operations' bottom. The derived part of the job (D36) protects only what each operation's
//!   own part keeps: a profile of the plates expects everything outside the plates removed,
//!   the tabs included, so a cut into a tab would not show there. That stricter part is built
//!   by `pathcraft-reference`'s own derivation, read only, from a profile of all the instances'
//!   outlines; a cut put into the separation beside an instance is caught in it.
//! - **Every gap at least the separation**, measured with the parts' true outlines in `f64`
//!   (`nesting::check_layout`, as `job.run` checks stored placements).
//! - **Byte-identical G-code.** The golden (`tests/golden/21-nest-sheet`, compared on every Tier 1
//!   platform and on wasm32-wasip1 by `cargo xtask golden`) and the same program on 1 and 8
//!   threads here. "Every platform" rests on those goldens and on architecture §10: the
//!   placements are data of the job, so the program follows from the file alone.
//! - The stored placements are what `job.nest` gives for the stored seed, on 1 and 8 threads.

use crate::Registry;
use crate::corpus_tests::ctx;
use crate::load::JobSource;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::nesting;
use crate::pipeline;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_oracle::ProgramFile;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const JOB: &str = "corpus/21-nest-sheet/job.json";
/// The separation the sheet keeps: the 6 mm end mill plus the gap of 2 mm.
const SEPARATION: f64 = 8.0;

fn loaded() -> crate::load::Loaded {
    load_job(
        &ctx(),
        &JobSource {
            path: Some(JOB.to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap()
}

/// The posted files of the stored job, by `job.run`, and its report.
fn run() -> (Vec<String>, Value) {
    let mut ctx = ctx();
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": JOB }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let files = v["value"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["text"].as_str().unwrap().to_owned())
        .collect();
    (files, v["value"]["report"].clone())
}

/// A closed rectangle `[x0, y0, x1, y1]`.
fn rect(r: [f64; 4]) -> Polyline {
    let v = |x: f64, y: f64| Vertex::line(Vec2::new(x, y));
    Polyline::new(
        vec![v(r[0], r[1]), v(r[2], r[1]), v(r[2], r[3]), v(r[0], r[3])],
        true,
    )
    .unwrap()
}

/// The stored job's program verified against the stock with every instance standing, its
/// outline as drawn (a block's: its box), its holes and everything around it cut to the
/// operations' bottom; `extra` are more outlines kept standing (workpiece frame). The
/// derivation is `pathcraft-reference`'s, from one profile of all the outlines.
fn verify_against_every_instance(extra: &[[f64; 4]]) -> pathcraft_oracle::Report {
    let ctx = ctx();
    let loaded = loaded();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (posted, _) = pipeline::post(&loaded, machine, &g).unwrap();
    let (mut input, _) = pipeline::verify_input(
        &loaded,
        machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    let origin = g.context.wcs_origin;
    // The drawings' instances as placed, and the blocks' instances by their boxes.
    let mut d = Vec::new();
    let raw = pipeline::load_parts(&ctx, &loaded, &mut d).unwrap();
    let (placed, spans) =
        nesting::placed_parts_with_spans(&loaded, g.setup_index, raw, nesting::Stock::Holds)
            .unwrap();
    let mut curves = Vec::new();
    for (id, p) in &placed {
        match p {
            PartGeom::Drawing { .. } => {
                curves.extend(pipeline::planar_in_workpiece(p, origin).unwrap().unwrap());
            }
            PartGeom::Solid(_) => {
                for s in &spans[id] {
                    let b = s.bbox;
                    curves.push(rect([
                        b.min.x - origin.x,
                        b.min.y - origin.y,
                        b.max.x - origin.x,
                        b.max.y - origin.y,
                    ]));
                }
            }
        }
    }
    curves.extend(extra.iter().map(|&r| rect(r)));
    let mut job = loaded.job.clone();
    let s = &mut job.setups[g.setup_index];
    let mut op = s.operations[0].clone();
    op.id = "every-instance".to_owned();
    op.geometry.part = Some("every-instance".to_owned());
    op.geometry.select = pathcraft_job::Selection::All;
    let bottom = s
        .operations
        .iter()
        .filter_map(|o| o.heights.bottom)
        .fold(f64::INFINITY, f64::min);
    op.heights.bottom = Some(bottom);
    s.operations = vec![op];
    let top = g.context.stock.max.z;
    let view = |id: &str| {
        (id == "every-instance").then_some(pathcraft_reference::PartView {
            curves: Some(curves.as_slice()),
            top,
            solid: None,
        })
    };
    let cuts = pathcraft_reference::setup_cuts(&job, g.setup_index, &view).unwrap();
    input.part = pathcraft_reference::derive::derived_part(g.context.stock, &cuts).unwrap();
    let files: Vec<ProgramFile> = posted
        .iter()
        .map(|f| ProgramFile {
            name: format!("T{}", f.tool),
            text: f.text.clone().into_bytes(),
            tool: Some(f.tool),
        })
        .collect();
    pathcraft_oracle::verify_sequence(&files, &input)
}

/// The M5 exit criterion: the oracle finds no gouge in any neighbouring part, with the job's own
/// derived part and with every instance of every part standing; a part put into the separation
/// beside an instance would be gouged, and is.
#[test]
fn nest_sheet_oracle_finds_no_gouge_in_any_neighbouring_part() {
    let (_, report) = run();
    assert_eq!(report["pass"], json!(true), "{report:#}");
    assert_eq!(report["metrics"]["max_gouge_mm"], json!(0.0));
    assert_eq!(report["counts"]["gouge"].as_u64().unwrap_or(0), 0);

    let strict = verify_against_every_instance(&[]);
    let gouges = strict.count(pathcraft_oracle::code::GOUGE);
    assert_eq!(gouges, 0, "{:#?}", strict.findings);
    assert_eq!(strict.metrics.max_gouge_mm, 0.0);

    // The check is sharp: a 1 mm square 3 mm outside an instance's straight side, inside the
    // separation where the profile's tool passes, is gouged.
    let loaded = loaded();
    let mut d = Vec::new();
    let raw = pipeline::load_parts(&ctx(), &loaded, &mut d).unwrap();
    let (_, spans) =
        nesting::placed_parts_with_spans(&loaded, 0, raw, nesting::Stock::Holds).unwrap();
    // A plate's box: its sides are straight in their middle (quarter turns only).
    let b = spans["plate"][0].bbox;
    let (x, y) = (b.max.x + 3.0, (b.min.y + b.max.y) / 2.0);
    let strict = verify_against_every_instance(&[[x - 0.5, y - 0.5, x + 0.5, y + 0.5]]);
    eprintln!(
        "21-nest-sheet: a square in the separation is gouged: {} findings, {} mm deep",
        strict.count(pathcraft_oracle::code::GOUGE),
        strict.metrics.max_gouge_mm
    );
    assert!(
        strict.count(pathcraft_oracle::code::GOUGE) > 0,
        "{:#?}",
        strict.findings
    );
}

/// The M5 exit criterion: every two instances, and every instance and the stock's edge, are at
/// least the separation (the tool's 6 mm plus the gap of 2 mm) apart, measured in `f64` with
/// the parts' true outlines.
#[test]
fn nest_sheet_every_gap_is_at_least_the_separation() {
    let ctx = ctx();
    let loaded = loaded();
    let s = &loaded.job.setups[0];
    let n = s.nesting.as_ref().unwrap();
    assert_eq!(n.instances.len(), 9);
    let ids: std::collections::BTreeSet<String> =
        n.instances.iter().map(|i| i.part.clone()).collect();
    assert_eq!(
        nesting::tool_diameter(&loaded.job, s, &ids).unwrap() + n.gap,
        SEPARATION
    );
    let mut d = Vec::new();
    let parts = pipeline::load_parts(&ctx, &loaded, &mut d).unwrap();
    let mut outlines = BTreeMap::new();
    for (pi, p) in loaded.job.parts.iter().enumerate() {
        let o =
            nesting::outline_of(&parts[&p.id], 0.0, &ctx.cancel, &format!("/parts/{pi}")).unwrap();
        outlines.insert(p.id.clone(), o);
    }
    let holes = nesting::sheet_holes(s, 0).unwrap();
    let cutting = nesting::cutting(&loaded.job, s);
    let rules = nesting::Rules {
        separation: SEPARATION,
        why: "the test's",
        cutting: &cutting,
        all_refuse: false,
    };
    let fixed = nesting::fixed_parts(&loaded.job, s, &n.instances);
    assert!(fixed.is_empty());
    let layout = nesting::check_layout(
        0,
        &n.instances,
        &fixed,
        &outlines,
        nesting::sheet(s).unwrap(),
        &holes,
        &rules,
        &ctx.cancel,
    )
    .unwrap();
    let (problems, min_gap) = (layout.problems, layout.min_gap);
    let messages: Vec<&str> = problems.iter().map(|p| p.message.as_str()).collect();
    assert!(messages.is_empty(), "{messages:#?}");
    let min_gap = min_gap.unwrap();
    eprintln!(
        "21-nest-sheet: the closest instances are {min_gap} mm apart, the separation {SEPARATION} mm"
    );
    assert!(min_gap >= SEPARATION, "{min_gap}");
    // Packed, not spread: the closest pair is within a millimetre of the separation.
    assert!(min_gap < SEPARATION + 1.0, "{min_gap}");
}

/// The M5 exit criterion: the stored job's G-code is byte-identical, here on 1 and on 8
/// threads and equal to the golden that `cargo xtask golden` compares on every platform.
#[test]
fn nest_sheet_gcode_is_byte_identical_on_1_and_8_threads() {
    let one = pathcraft_strategy::par::with_threads(1, run).unwrap();
    let eight = pathcraft_strategy::par::with_threads(8, run).unwrap();
    assert_eq!(one.0, eight.0);
    assert_eq!(one.1, eight.1);
    assert_eq!(one.0.len(), 1);
    let golden = crate::corpus_tests::root().join("tests/golden/21-nest-sheet/expected.nc");
    let want = std::fs::read_to_string(golden).unwrap_or_default();
    // A blessing run writes the golden after this test may have read it.
    if std::env::var_os("PATHCRAFT_BLESS").is_none() {
        assert!(want == one.0[0], "the program differs from its golden");
    }
}

/// The stored placements are `job.nest`'s for the stored seed and copies, the same on 1 and 8
/// threads. Placements are data of the job (jagua-rs turns outlines in `f32`, so another
/// platform's search may place them otherwise; the G-code follows the stored ones), so the
/// comparison with the stored layout runs where it was made, x86_64 Linux.
#[test]
fn nest_sheet_placements_are_job_nests() {
    let stored: Value = serde_json::from_str::<Value>(
        &std::fs::read_to_string(crate::corpus_tests::root().join(JOB)).unwrap(),
    )
    .unwrap()["setups"][0]["nesting"]["instances"]
        .clone();
    // Nested again from the file: its instances keep their ids and are all placed anew.
    let params = json!({
        "path": JOB,
        "seed": 2026,
        "parts": [
            { "part": "plate", "copies": 3 },
            { "part": "tab", "copies": 3 },
            { "part": "block", "copies": 3 }
        ]
    });
    let nest = || {
        let mut ctx = ctx();
        let mut v = Registry::new()
            .invoke(&mut ctx, "job.nest", params.clone())
            .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
        v["value"]["instances"].take()
    };
    let one = pathcraft_strategy::par::with_threads(1, nest).unwrap();
    let eight = pathcraft_strategy::par::with_threads(8, nest).unwrap();
    assert_eq!(one, eight);
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let as_numbers = |v: &Value| -> Vec<(String, f64, f64, f64)> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|i| {
                    let p = &i["placement"];
                    (
                        i["id"].as_str().unwrap().to_owned(),
                        p["offset"][0].as_f64().unwrap(),
                        p["offset"][1].as_f64().unwrap(),
                        p["rotation_deg"].as_f64().unwrap_or(0.0),
                    )
                })
                .collect()
        };
        assert_eq!(as_numbers(&one), as_numbers(&stored));
    }
}
