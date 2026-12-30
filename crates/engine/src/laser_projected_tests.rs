//! A laser line projected onto a 3D part through the engine (M5.15): the corpus dome's job
//! runs, its beam moves keep the focus on the dome's surface and the oracle's laser checks pass
//! them; a Z axis too slow for the dome's slopes at the beam feed holds the focus above the
//! surface with warnings and still passes; curves that leave the part are said.

use super::*;
use crate::corpus_tests::dome_z;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-dc-laser-400x400.json");

/// The corpus dome's files in memory, its job after `edit`.
fn host_with(edit: impl Fn(&mut Value)) -> MemHost {
    let dir = root().join("corpus/37-laser-dome");
    let host = MemHost::default();
    for f in ["part.dxf", "dome.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("dome/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    edit(&mut job);
    host.0.borrow_mut().insert(
        "dome/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    host
}

/// Runs the job on the laser router, its Z axis at `z_feed` mm/min.
fn run(host: &MemHost, z_feed: f64) -> Result<Value, CommandError> {
    let mut m = Machine::from_json(MACHINE).unwrap();
    for a in &mut m.axes {
        if let pathcraft_job::Axis::Linear { name, max_feed, .. } = a
            && name == "Z"
        {
            *max_feed = z_feed;
        }
    }
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "dome/job.json", "output": "out.nc" }),
    )
}

fn codes(v: &Value, severity: &str) -> Vec<String> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == severity)
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect()
}

/// The burning moves of a laser program (G1 with S above 0) as their end points, in the WCS.
fn burns(program: &str) -> Vec<(f64, f64, f64)> {
    let (mut x, mut y, mut z, mut s) = (0.0, 0.0, 0.0, 0.0);
    let mut out = Vec::new();
    for line in program.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        x = word('X').unwrap_or(x);
        y = word('Y').unwrap_or(y);
        z = word('Z').unwrap_or(z);
        s = word('S').unwrap_or(s);
        if line.starts_with("G1") && s > 0.0 {
            out.push((x, y, z));
        }
    }
    out
}

#[test]
fn the_dome_job_burns_on_the_surface_and_passes() {
    let host = host_with(|_| {});
    let v = run(&host, 800.0).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report}");
    assert!(codes(&v, "warning").is_empty(), "{v:#}");
    let coverage = report["metrics"]["laser_coverage_pct"].as_f64().unwrap();
    assert!(coverage > 99.9, "{coverage}");
    let files = host.0.borrow();
    let program = String::from_utf8(files["out.nc"].clone()).unwrap();
    let pts = burns(&program);
    assert!(pts.len() > 50, "{program}");
    // The WCS's Z zero is the stock top (10): each burning move ends on the dome, or 0.2 mm
    // below it on the circle's second pass. The focus follows the dome's mesh, a 1 mm grid,
    // which lies up to 0.02 mm from the analytic dome at its rim's kink.
    let mut below = 0;
    for &(x, y, z) in &pts {
        let d = dome_z(x, y) - 10.0 - z;
        assert!(d.abs() < 0.02 || (d - 0.2).abs() < 0.02, "{x} {y} {z}: {d}");
        if (d - 0.2).abs() < 0.02 {
            below += 1;
        }
    }
    assert!(below > 10, "{below}");
}

/// A Z axis too slow for the dome's slopes at the beam feed would hold the focus up to about
/// 3 mm above them, beyond the 0.3 mm focus tolerance, which the oracle blocks (D159): the
/// operation is refused before anything is posted, at its feed, with the cause and the ways
/// out. Within a wide tolerance the focus is held above the slopes, never below the surface,
/// with the warning, and the oracle passes it.
#[test]
fn a_z_axis_too_slow_for_the_slopes_is_refused_beyond_the_focus_tolerance() {
    // One pass of the circle, so every burn has its focus at or above the surface.
    let one_pass = |tolerance: f64| {
        host_with(move |job| {
            for op in job["setups"][0]["operations"].as_array_mut().unwrap() {
                op["kind"]["laser_line"]["onto"]["focus_tolerance"] = json!(tolerance);
            }
            let ring = &mut job["setups"][0]["operations"][1]["kind"]["laser_line"];
            ring.as_object_mut().unwrap().remove("passes");
            ring.as_object_mut().unwrap().remove("focus_step");
        })
    };
    let host = one_pass(0.3);
    let e = run(&host, 200.0).unwrap_err();
    assert_eq!(e.code, "focus_error", "{e}: {:?}", e.diagnostics);
    for part in [
        "max_feed 200 mm/min",
        "faster Z axis",
        "lower the beam feed",
    ] {
        assert!(e.message.contains(part), "{part}: {e}");
    }
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p.ends_with("/feeds/cut")),
        "{:?}",
        e.location
    );
    assert!(host.0.borrow().get("out.nc").is_none());
    let host = one_pass(5.0);
    let v = run(&host, 200.0).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    let w = codes(&v, "warning");
    assert!(w.contains(&"focus_slope".to_owned()), "{w:?}");
    let files = host.0.borrow();
    let program = String::from_utf8(files["out.nc"].clone()).unwrap();
    // Never below the surface (the dome's mesh, within 0.02 mm of the analytic dome).
    for (x, y, z) in burns(&program) {
        assert!(z >= dome_z(x, y) - 10.0 - 0.02, "{x} {y} {z}");
    }
}

#[test]
fn curves_that_leave_the_dome_are_said() {
    // The dome moved 8 mm along X: the wave starts beside it.
    let host = host_with(|job| {
        job["parts"][1]["transform"] = json!([[1, 0, 0, 8], [0, 1, 0, 0], [0, 0, 1, 0]]);
        job["setups"][0]["stock"]["shape"]["box"]["max"] = json!([70, 40, 10]);
    });
    let v = run(&host, 800.0).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let off: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "off_part")
        .collect();
    assert_eq!(off.len(), 1, "{v:#}");
    assert!(
        off[0]["message"]
            .as_str()
            .unwrap()
            .contains("the first at (4, 20)"),
        "{off:?}"
    );
    // The oracle says the stretch beside the dome is not burnt.
    assert!(
        codes(&v, "warning").contains(&"unburnt".to_owned()),
        "{v:#}"
    );
}

/// The laser head is judged against the stock box (`laser::verification_part`): with the stock
/// 30 mm high, the dome's flat top lies 26 mm below the stock top, deeper than the 20 mm focus
/// distance, so the head would be inside the stock there and the run is refused with
/// `head_contact` (an open item of the roadmap: the conservative check is kept).
#[test]
fn a_surface_deeper_than_the_focus_distance_below_the_stock_top_is_head_contact() {
    let host = host_with(|job| {
        job["setups"][0]["stock"]["shape"]["box"]["max"] = json!([60, 40, 30]);
        job["parts"][0]["transform"][2][3] = json!(30);
    });
    let e = run(&host, 800.0).unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e}");
    assert!(
        e.diagnostics.iter().any(|d| d.code == "head_contact"),
        "{:?}",
        e.diagnostics
    );
    assert!(!host.0.borrow().contains_key("out.nc"));
}

/// The engine's own check of the part a laser line is projected onto: a part id the setup's
/// parts do not hold as a 3D part is `invalid_job` (the validator refuses it first in a job).
#[test]
fn the_part_projected_onto_must_be_a_loaded_3d_part() {
    let parts = BTreeMap::new();
    let e = crate::laser::onto_solid(&parts, "dome", pathcraft_geom::Vec3::ZERO).unwrap_err();
    assert_eq!(e.code, "invalid_job");
    assert!(e.message.contains("part `dome` is not a 3D part"), "{e}");
}

/// `program` with `dz` added to the Z word of the burning lines (G1 with the beam on) that
/// `which` selects, by their index among the burning lines that have a Z word.
pub(crate) fn shifted(program: &str, dz: f64, which: impl Fn(usize) -> bool) -> (String, usize) {
    let mut k = 0;
    let mut s = 0.0;
    let mut out = String::new();
    for line in program.lines() {
        if let Some(v) = line
            .split_whitespace()
            .find_map(|w| w.strip_prefix('S').and_then(|v| v.parse::<f64>().ok()))
        {
            s = v;
        }
        let mut line = line.to_owned();
        let z = line.split_whitespace().any(|w| {
            w.strip_prefix('Z')
                .is_some_and(|v| v.parse::<f64>().is_ok())
        });
        if line.starts_with("G1") && s > 0.0 && z {
            if which(k) {
                let words: Vec<String> = line
                    .split_whitespace()
                    .map(
                        |w| match w.strip_prefix('Z').and_then(|v| v.parse::<f64>().ok()) {
                            Some(z) => format!("Z{}", ((z + dz) * 1000.0).round() / 1000.0),
                            None => w.to_owned(),
                        },
                    )
                    .collect();
                line = words.join(" ");
            }
            k += 1;
        }
        out.push_str(&line);
        out.push('\n');
    }
    (out, k)
}

/// D159 end to end (M2m.7, M2m's exit criterion): the dome's projected program verifies; the
/// same program with its focus 2 mm above or below the dome's surface, or one burning move off
/// by 2 mm, is blocked as `focus_off_surface` through `gcode.verify`, judged against the job's
/// `onto` part and `focus_tolerance` (0.3 mm).
#[test]
fn a_projected_program_out_of_focus_is_blocked() {
    let host = host_with(|_| {});
    let v = run(&host, 800.0).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let program = String::from_utf8(host.0.borrow()["out.nc"].clone()).unwrap();
    // The burning lines with a Z word: the middle one is "one mark off".
    let (_, n) = shifted(&program, 0.0, |_| false);
    assert!(n > 10, "{n}");
    let one = n / 2;
    let verify = |text: String| {
        host.0
            .borrow_mut()
            .insert("dome/fault.nc".to_owned(), text.into_bytes());
        let mut m = Machine::from_json(MACHINE).unwrap();
        m.id = "generic-grbl-dc-laser-400x400".into();
        let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
        Registry::new()
            .invoke(
                &mut ctx,
                "gcode.verify",
                json!({ "gcode": ["dome/fault.nc"], "path": "dome/job.json" }),
            )
            .unwrap()
    };
    let focus_codes = |v: &Value| -> Vec<String> {
        v["value"]["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["severity"] == "block")
            .map(|f| f["code"].as_str().unwrap().to_owned())
            .collect()
    };
    let same = verify(program.clone());
    assert_eq!(same["value"]["pass"], json!(true), "{same:#}");
    for (name, text) in [
        ("2 mm high", shifted(&program, 2.0, |_| true).0),
        ("2 mm low", shifted(&program, -2.0, |_| true).0),
        ("one mark off", shifted(&program, 2.0, |k| k == one).0),
    ] {
        assert_ne!(text, program, "{name}: nothing changed");
        let v = verify(text);
        assert_eq!(v["value"]["pass"], json!(false), "{name}: {v:#}");
        let codes = focus_codes(&v);
        assert!(
            codes.iter().any(|c| c == "focus_off_surface"),
            "{name}: {codes:?}"
        );
    }
}
