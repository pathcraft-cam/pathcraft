//! An engraving projected onto a 3D part through the engine (M5.14): the corpus barrel's job
//! runs, the lines are engraved into the curved top at their depth and the oracle passes them
//! against the engraved model; the part an engraving is projected onto must be a 3D part of the
//! job; and the model is tight enough to catch a line cut too deep or beside its curve.

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus barrel's files in memory, its job after `edit`.
fn host_with(edit: impl Fn(&mut Value)) -> MemHost {
    let dir = root().join("corpus/33-engrave-barrel");
    let host = MemHost::default();
    for f in ["part.dxf", "barrel.stl", "part.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("barrel/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    edit(&mut job);
    host.0.borrow_mut().insert(
        "barrel/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    host
}

fn run(host: &MemHost) -> Result<Value, CommandError> {
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "barrel/job.json", "output": "out.nc" }),
    )
}

#[test]
fn the_engraved_barrel_runs_and_passes() {
    let host = host_with(|_| {});
    let v = run(&host).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report}");
    assert_eq!(report["metrics"]["max_gouge_mm"], json!(0.0));
    assert_eq!(report["metrics"]["max_leftover_mm"], json!(0.0));
    assert_eq!(report["metrics"]["coverage_pct"], json!(100.0));
    let warnings: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "warning")
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
    let width: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "cut_width")
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        width,
        [
            "tool T2 (60 degree V-bit, 3.175 mm, a V-bit) cuts a line 0.231 mm wide at the top, \
             0.2 mm deep (0 mm at the tip, 60° included angle), measured along the tool axis \
             below the part's surface"
        ]
    );
    // The bit comes down onto the rectangle's first corner (8, 3) with its tip the depth below
    // the barrel there (the barrel is nowhere steeper than the flank, so the tip touches it:
    // 12 − 30 + √(30² − 12²) − 0.2 = 9.2955, z −2.705 from the stock top), and leaves every
    // line straight up to the stock top.
    let files = host.0.borrow();
    let bit = String::from_utf8(files["out.T2.nc"].clone()).unwrap();
    assert!(bit.contains("G0 X8 Y3\nG0 Z1\nG1 Z-2.705 F150\n"), "{bit}");
    assert!(bit.contains("G1 Z0 F150\nG0 Z5\n"), "{bit}");
    depth_bound(&bit);
}

/// The part an engraving is projected onto is checked by the job's validator: a drawing is
/// refused at `onto.part`, and nothing is written.
#[test]
fn the_part_engraved_onto_must_be_a_3d_part() {
    let host = host_with(|job| {
        job["setups"][0]["operations"][1]["kind"]["engrave"]["onto"]["part"] = json!("drawing");
    });
    let e = run(&host).unwrap_err();
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "unsupported" && d.message.contains("projected onto a 3D part")),
        "{e}: {:?}",
        e.diagnostics
    );
    assert!(!host.0.borrow().contains_key("out.T2.nc"));
}

/// The top of `barrel.stl` at `y`: the cylinder's chords between its grid nodes every 0.5 mm
/// (the surface the strategy engraves into; its nodes lie on the cylinder).
fn barrel_facets(y: f64) -> f64 {
    let z = |y: f64| 12.0 - 30.0 + (900.0 - (y - 15.0) * (y - 15.0)).sqrt();
    let y = y.clamp(0.0, 30.0);
    let j = (y / 0.5).floor().min(59.0);
    let (y0, y1) = (j * 0.5, j * 0.5 + 0.5);
    z(y0) + (z(y1) - z(y0)) * (y - y0) / 0.5
}

/// No point of the V-bit cuts deeper than the depth (0.2 mm) plus the chord tolerance
/// (0.002 mm) below the barrel along Z, at every vertex and mid-point of the program's cutting
/// moves, over the cone's footprint (its envelope written out here: ρ / tan 30°). The oracle has
/// no check of the depth along the axis (it judges against the verify part); this is its guard.
fn depth_bound(program: &str) {
    let rise = 1.0 / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(30.0));
    let big_r = 3.175 / 2.0;
    let (mut x, mut y, mut z) = (0.0, 0.0, 5.0);
    let mut moves = 0;
    let mut deepest = f64::NEG_INFINITY;
    for line in program.lines() {
        let (mut nx, mut ny, mut nz) = (x, y, z);
        for w in line.split(' ') {
            let num = |s: &str| s.get(1..).and_then(|v| v.parse::<f64>().ok());
            match w.chars().next() {
                Some('X') => nx = num(w).unwrap_or(nx),
                Some('Y') => ny = num(w).unwrap_or(ny),
                Some('Z') => nz = num(w).unwrap_or(nz),
                _ => {}
            }
        }
        if line.starts_with("G1") && nz < 0.0 && z < 0.0 {
            moves += 1;
            for t in [0.0, 0.5, 1.0] {
                // The tip in the part's frame (the WCS z is from the stock top, 12 mm).
                let tip = (x + (nx - x) * t, y + (ny - y) * t, z + (nz - z) * t + 12.0);
                for i in 0..=40 {
                    let rho = big_r * i as f64 / 40.0;
                    for k in 0..48 {
                        let phi = std::f64::consts::TAU * k as f64 / 48.0;
                        let py = tip.1 + rho * pathcraft_geom::m::sin(phi);
                        let cut = barrel_facets(py) - (tip.2 + rise * rho);
                        deepest = deepest.max(cut);
                    }
                }
            }
        }
        (x, y, z) = (nx, ny, nz);
    }
    assert!(moves > 100, "{moves} cutting moves");
    assert!(
        deepest <= 0.2 + 0.002,
        "the bit cuts {deepest} mm below the barrel"
    );
    assert!(
        deepest >= 0.2 - 0.002,
        "the bit cuts only {deepest} mm below the barrel"
    );
}
