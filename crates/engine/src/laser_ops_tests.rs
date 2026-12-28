//! Laser operations through the engine (M5.13): a laser setup is planned, linked, posted in
//! GRBL's laser mode and verified by the oracle's laser checks (`verify_laser`, oracle.md §2b)
//! through `job.run`; the program arms with M4, burns at S = power × s_full, is dark on every
//! rapid; a setup whose machine has no laser, or a dialect without a laser mode, is refused, and
//! nothing a laser setup writes skips the verification.

use super::*;
use crate::tests::MemHost;
use serde_json::json;

const LASER_MACHINE: &str = include_str!("../../../machines/generic-grbl-dc-laser-400x400.json");
const PLAIN_MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const LINUXCNC: &str = include_str!("../../../machines/generic-linuxcnc-400x300.json");

/// A sign in mm: an open zigzag (curve 0), a closed 30 × 20 rectangle (curve 1) and a circle of
/// radius 8 (curve 2), in the job frame.
pub(crate) fn sign_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n0\n";
    for (x, y) in [(10.0, 50.0), (20.0, 40.0), (30.0, 50.0), (40.0, 40.0)] {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(10.0, 10.0), (40.0, 10.0), (40.0, 30.0), (10.0, 30.0)] {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nCIRCLE\n8\n0\n10\n70\n20\n25\n40\n8\n";
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The sign job on the laser router: the zigzag and the circle burnt as lines, the
/// rectangle filled.
pub(crate) fn sign_job(dxf_hash: &str) -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "sign" },
        "machine": { "ref": { "id": "generic-grbl-dc-laser-400x400" } },
        "tools": [],
        "lasers": [{ "id": "diode", "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }],
        "parts": [{ "id": "sign", "source": { "path": "sign.dxf", "sha256": dxf_hash, "format": "dxf" } }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 3] } },
                       "material": { "wood": { "kind": "plywood" } } },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [
                {
                    "id": "lines", "tool": "diode",
                    "kind": { "laser_line": { "power": 0.6 } },
                    "geometry": { "select": { "curves": [0, 2] } },
                    "feeds": { "rpm": 0, "cut": 1500, "plunge": 300 }
                },
                {
                    "id": "fill", "tool": "diode",
                    "kind": { "laser_fill": { "power": 0.35, "overscan": 1.5 } },
                    "geometry": { "select": { "curves": [1] } },
                    "feeds": { "rpm": 0, "cut": 2500, "plunge": 300 }
                }
            ]
        }]
    })
}

fn ctx(job: &Value, machines: &[&str]) -> (Ctx, MemHost) {
    let host = MemHost::default();
    for (p, b) in [
        ("j/sign.dxf", sign_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ] {
        host.0.borrow_mut().insert(p.to_owned(), b);
    }
    let machines = machines
        .iter()
        .map(|t| {
            let m = Machine::from_json(t).unwrap();
            (m.id.clone(), m)
        })
        .collect();
    (Ctx::new(Box::new(host.clone()), machines), host)
}

fn hash() -> String {
    sha256::hex(&sign_dxf())
}

fn run(job: &Value, machines: &[&str]) -> (Result<Value, CommandError>, MemHost) {
    let (mut c, host) = ctx(job, machines);
    let r = Registry::new().invoke(
        &mut c,
        "job.run",
        json!({ "path": "j/job.json", "output": "out.nc" }),
    );
    (r, host)
}

fn ok(r: Result<Value, CommandError>) -> Value {
    r.unwrap_or_else(|e| {
        panic!(
            "{e}\n{}",
            serde_json::to_string_pretty(&e.diagnostics).unwrap()
        )
    })
}

#[test]
fn a_laser_job_is_posted_in_laser_mode_and_passes_the_oracles_laser_checks() {
    let (r, host) = run(&sign_job(&hash()), &[LASER_MACHINE]);
    let v = ok(r);
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{v:#}");
    // The whole drawing burnt: the lines along their length, the rectangle by area.
    let coverage = report["metrics"]["laser_coverage_pct"].as_f64().unwrap();
    assert!(coverage > 99.9, "{coverage}: {v:#}");
    let off = report["metrics"]["laser_off_track_mm"].as_f64().unwrap();
    assert!(off < 0.005, "{off}");
    let files = v["value"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{v:#}");
    let path = files[0]["path"].as_str().unwrap();
    let text = String::from_utf8(host.0.borrow().get(path).cloned().unwrap()).unwrap();
    assert!(
        text.contains("(Laser mode: set $32=1 and $30=12000 before running)"),
        "{text}"
    );
    assert!(text.contains("\nM4 S0\n"), "{text}");
    // S = power × s_full: 0.6 × 12000 and 0.35 × 12000.
    assert!(text.contains(" S7200"), "{text}");
    assert!(text.contains(" S4200"), "{text}");
    // Dark on every rapid, no spindle start, coolant or tool change.
    let (mut armed, mut s) = (false, 0.0);
    for line in text.lines().filter(|l| !l.starts_with('(')) {
        for w in line.split(' ') {
            assert!(
                !["M3", "M6", "M7", "M8", "M9"].contains(&w) && !w.starts_with('T'),
                "{line}"
            );
            match w {
                "M4" => armed = true,
                "M5" => armed = false,
                _ => {}
            }
            if let Some(x) = w.strip_prefix('S') {
                s = x.parse().unwrap();
            }
        }
        if line.starts_with("G0") {
            assert!(!armed || s == 0.0, "a rapid with the beam on: {line}");
        }
    }
}

#[test]
fn a_laser_setup_on_a_machine_without_a_laser_or_a_laser_mode_is_refused() {
    let mut job = sign_job(&hash());
    job["machine"] = json!({ "ref": { "id": "generic-grbl-300x300" } });
    let (r, host) = run(&job, &[PLAIN_MACHINE]);
    let e = r.unwrap_err();
    assert_eq!(e.code, "invalid_job", "{e}");
    assert!(
        e.diagnostics.iter().any(|d| d.code == "unsupported"
            && matches!(&d.location, Some(Location::File { pointer: Some(p), .. })
                    if p == "/setups/0/operations/0/tool")),
        "{:?}",
        e.diagnostics
    );
    assert!(host.0.borrow().get("out.nc").is_none());
    // A LinuxCNC machine with a laser: its dialect has no laser output.
    let mut m: Value = serde_json::from_str(LINUXCNC).unwrap();
    m["laser"] = json!({ "s_full": 1000 });
    let mut job = sign_job(&hash());
    job["machine"] = json!({ "inline": m });
    let (r, host) = run(&job, &[]);
    let e = r.unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(host.0.borrow().get("out.nc").is_none());
}

#[test]
fn a_laser_job_with_passes_cuts_lower_and_still_passes() {
    let mut job = sign_job(&hash());
    job["setups"][0]["operations"][0]["kind"] =
        json!({ "laser_line": { "power": 0.9, "passes": 3, "focus_step": 0.5 } });
    let (r, host) = run(&job, &[LASER_MACHINE]);
    let v = ok(r);
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    let path = v["value"]["files"][0]["path"].as_str().unwrap().to_owned();
    let text = String::from_utf8(host.0.borrow().get(&path).cloned().unwrap()).unwrap();
    // The circle's passes are one loop, the focus stepped down at the beam off between them.
    assert!(text.contains("\nG1 Z-0.5 F300 S0\n"), "{text}");
    assert!(text.contains("\nG1 Z-1 F300 S0\n"), "{text}");
    assert!(text.contains(" S10800"), "{text}");
}

#[test]
fn a_laser_job_validates_and_its_spindle_free_operations_say_so() {
    let (mut c, _) = ctx(&sign_job(&hash()), &[LASER_MACHINE]);
    let v = Registry::new()
        .invoke(&mut c, "job.validate", json!({ "path": "j/job.json" }))
        .unwrap();
    assert_eq!(v["value"]["operations"], json!(2), "{v:#}");
    // A spindle speed on a laser operation is refused, never dropped.
    let mut job = sign_job(&hash());
    job["setups"][0]["operations"][1]["feeds"]["rpm"] = json!(12000);
    let (r, _) = run(&job, &[LASER_MACHINE]);
    let e = r.unwrap_err();
    assert!(
        e.diagnostics.iter().any(|d| d.code == "unsupported"),
        "{:?}",
        e.diagnostics
    );
}

/// The heights (WCS Z) at which the rapids of `text` move in XY, in order.
fn xy_rapid_heights(text: &str) -> Vec<f64> {
    let mut z = f64::NAN;
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('(')) {
        let words: Vec<&str> = line.split(' ').collect();
        let xy = words
            .iter()
            .any(|w| w.starts_with('X') || w.starts_with('Y'));
        if words.first() == Some(&"G0") && xy {
            out.push(z);
        }
        for w in &words {
            if let Some(v) = w.strip_prefix('Z') {
                z = v.parse().unwrap();
            }
        }
    }
    out
}

/// D161 (M2m.10): a laser's rapids cross at the highest focus height on their way, not at the
/// clearance height. The sign's lines (the zigzag, then the circle) are joined across at the
/// focus height, the stock top; a clamp standing 10 mm above the stock across that way lifts
/// the crossing to its top. The first XY move of the file stays at the clearance height, and
/// the oracle passes both programs, whose head it judges over every rapid's dog-leg box.
#[test]
fn a_laser_crosses_at_the_focus_height_and_over_a_clamp_on_its_way() {
    let lines = |fixtures: Value| {
        let mut job = sign_job(&hash());
        job["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        job["setups"][0]["fixtures"] = fixtures;
        let (r, host) = run(&job, &[LASER_MACHINE]);
        let v = ok(r);
        assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
        let path = v["value"]["files"][0]["path"].as_str().unwrap().to_owned();
        let text = String::from_utf8(host.0.borrow().get(&path).cloned().unwrap()).unwrap();
        (
            xy_rapid_heights(&text),
            v["value"]["cycle_time"]["rapid_s"].as_f64(),
        )
    };
    // The clearance height is 5 mm above the stock top (Z 0); the focus is on the stock top.
    let (plain, plain_s) = lines(json!([]));
    assert_eq!(plain, [5.0, 0.0], "{plain:?}");
    // A clamp from X 50 to 55 across the stock, 10 mm above its top (3 mm): the clearance
    // height is 5 mm above the clamp.
    let clamp = json!([{ "name": "clamp", "shape": { "box": { "min": [50, 0, 0], "max": [55, 60, 13] } } }]);
    let (over, over_s) = lines(clamp);
    assert_eq!(over, [15.0, 10.0], "{over:?}");
    assert!(over_s > plain_s, "{over_s:?} {plain_s:?}");
}
