//! `retract: minimum` through the engine (M2h.16, D121): a setup that uses it is judged under
//! the oracle's keep-down rapid policy with the owner's clearance, and its programs pass it;
//! the other operations of the setup keep their programs but for higher descents.

use crate::tests::ctx_with;
use crate::*;
use serde_json::json;

/// A DXF in mm with the 40 × 30 mm square from (0, 0), sharp corners.
fn square_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0, 0), (40, 0), (40, 30), (0, 30)] {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The square pocketed 3 mm deep with the 6 mm end mill (retract `rough`), then its corners
/// with the 2 mm end mill (`rest: true`, retract `rest`). The square lies from (30, 15) to
/// (70, 45) in the WCS: its walls on whole millimetres, cell boundaries of the keep-down
/// heightfield (cells of 0.25 mm from the stock's corner at the WCS origin).
fn job(rough: &str, rest: &str) -> Value {
    let dxf = square_dxf();
    let hash = sha256::hex(&dxf);
    commands::job::example_job_with(|v| {
        v["tools"].as_array_mut().unwrap().push(json!({
            "id": "flat2",
            "tool": {
                "number": 2, "name": "2 mm flat", "cutter": { "kind": "flat", "d": 2 },
                "flute_length": 8, "shank_d": 3, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        }));
        v["parts"] = json!([{ "id": "plate", "source": { "path": "plate.dxf", "sha256": hash, "format": "dxf" },
            "transform": [[1,0,0,30],[0,1,0,15],[0,0,1,21]] }]);
        v["setups"][0]["operations"] = json!([
            { "id": "rough", "tool": "flat6", "kind": { "pocket": {} },
              "heights": { "bottom": -3.0, "step_down": 1.5 },
              "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
              "linking": { "retract": rough } },
            { "id": "rest", "tool": "flat2", "kind": { "pocket": { "rest": true } },
              "heights": { "bottom": -3.0 },
              "feeds": { "rpm": 24000, "cut": 600, "plunge": 200 },
              "linking": { "retract": rest } }
        ]);
    })
}

/// The answer of `job.run` on `job` (its value and diagnostics); it panics on an error (a
/// failed verification included).
fn run(job: &Value) -> Value {
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", square_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ]);
    Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))
}

fn texts(v: &Value) -> Vec<String> {
    v["value"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["text"].as_str().unwrap().to_owned())
        .collect()
}

/// A program's moves as (rapid, x, y, z), in the WCS.
fn moves(program: &str) -> Vec<(bool, f64, f64, f64)> {
    let (mut x, mut y, mut z) = (0.0, 0.0, f64::INFINITY);
    let mut out = Vec::new();
    for line in program.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        let rapid = line.starts_with("G0 ");
        let feed = line.starts_with("G1 ") || line.starts_with("G2 ") || line.starts_with("G3 ");
        if !(rapid || feed) {
            continue;
        }
        x = word('X').unwrap_or(x);
        y = word('Y').unwrap_or(y);
        z = word('Z').unwrap_or(z);
        out.push((rapid, x, y, z));
    }
    out
}

/// Rapids up to safe_z (5) after the first feed and before the last feed: full retracts
/// between two cuts.
fn retracts_between_cuts(program: &str) -> usize {
    let m = moves(program);
    let first = m.iter().position(|t| !t.0);
    let last = m.iter().rposition(|t| !t.0);
    let (Some(first), Some(last)) = (first, last) else {
        return 0;
    };
    m.get(first..last)
        .unwrap_or_default()
        .windows(2)
        .filter(|w| w[1].0 && w[1].3 == 5.0 && w[0].3 < 5.0)
        .count()
}

fn codes(v: &Value) -> Vec<String> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect()
}

/// Both operations with `minimum`: the program passes the oracle under the keep-down policy, no
/// move between two cuts retracts to safe_z, the lifts and descents are at the heights the
/// heightfield gives (the material's bound plus the clearance 1 mm, the margin 0.05 mm and the
/// heightfield's tolerance 0.02 mm), and the walls on cell boundaries are cleared by them.
#[test]
fn a_pocket_with_minimum_retracts_lifts_low_and_passes_the_oracle() {
    let v = run(&job("minimum", "minimum"));
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        v["value"]["report"]
    );
    let files = texts(&v);
    assert_eq!(files.len(), 2);
    for (k, f) in files.iter().enumerate() {
        assert_eq!(retracts_between_cuts(f), 0, "file {k}");
    }
    // Over the stock's top (0): 1.07; over the pocket's floor (−3): −1.93.
    let lifts: Vec<f64> = files
        .iter()
        .flat_map(|f| moves(f))
        .filter(|m| m.0 && m.3 < 5.0)
        .map(|m| m.3)
        .collect();
    assert!(lifts.contains(&1.07), "{lifts:?}");
    assert!(lifts.iter().all(|z| *z >= -1.93), "{lifts:?}");
    let c = codes(&v);
    assert!(c.iter().any(|c| c == "minimum_retracts"), "{c:?}");
    assert!(!c.iter().any(|c| c == "keep_down_material"), "{c:?}");
}

/// One `minimum` and one `full` operation in one setup (the lead's condition on D121): the
/// program passes the oracle under the keep-down policy, and the `full` operation's file is its
/// file in a setup without `minimum` but for its rapids, which keep their places and only stop
/// their descents higher.
#[test]
fn a_full_operation_beside_a_minimum_one_differs_only_in_its_descents() {
    let mixed = run(&job("minimum", "full"));
    assert_eq!(
        mixed["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        mixed["value"]["report"]
    );
    let plain = run(&job("full", "full"));
    assert_eq!(plain["value"]["report"]["pass"], json!(true));
    let (m, p) = (texts(&mixed), texts(&plain));
    // The rest pass, the 2 mm tool's file.
    let (mm, pm) = (moves(&m[1]), moves(&p[1]));
    assert_eq!(mm.len(), pm.len());
    let mut higher = 0;
    for (a, b) in mm.iter().zip(&pm) {
        assert_eq!((a.0, a.1, a.2), (b.0, b.1, b.2), "{a:?} vs {b:?}");
        if a.3 != b.3 {
            assert!(
                a.0 && a.3 > b.3,
                "only rapid descents stop higher: {a:?} vs {b:?}"
            );
            higher += 1;
        }
    }
    assert!(higher > 0);
    // Its feed moves are the same lines.
    let feeds = |t: &str| {
        t.lines()
            .filter(|l| l.starts_with("G1") || l.starts_with("G2") || l.starts_with("G3"))
            .count()
    };
    assert_eq!(feeds(&m[1]), feeds(&p[1]));
    // The `full` file's retracts between cuts are still there.
    assert!(retracts_between_cuts(&m[1]) > 0);
    assert_eq!(retracts_between_cuts(&m[0]), 0);
}

/// `17-hemisphere-r25` with `retract: minimum` on its 8 mm end mill's two operations (the rough
/// and the dome's foot), edited in memory (the corpus job keeps `full` for them, its goldens
/// M2g's exit criterion): the program passes the oracle under the keep-down policy, and no move
/// between two cuts of those operations retracts to safe_z, where the material in between
/// always lies lower (the M2h.16 exit criterion). Their file retracts to safe_z only after its
/// last cut.
#[test]
fn hemisphere_with_minimum_never_retracts_to_safe_z_between_cuts() {
    let root = crate::corpus_tests::root();
    let dir = root.join("corpus/17-hemisphere-r25");
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    for op in job["setups"][0]["operations"].as_array_mut().unwrap() {
        if op["tool"] == "flat8" {
            op["linking"] = json!({ "retract": "minimum" });
        }
    }
    let mut ctx = ctx_with(&[
        ("h/part.stl", std::fs::read(dir.join("part.stl")).unwrap()),
        ("h/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]);
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "h/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        v["value"]["report"]
    );
    let files = texts(&v);
    // T1: the end mill's rough and foot; T2: the ball's finishing (keep_down), unchanged rules.
    assert_eq!(files.len(), 2);
    let t1 = &files[0];
    assert_eq!(retracts_between_cuts(t1), 0);
    let low = moves(t1).iter().filter(|m| m.0 && m.3 < 5.0).count();
    let notes: Vec<String> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "minimum_retracts")
        .map(|d| d["message"].as_str().unwrap().to_owned())
        .collect();
    eprintln!("T1: {low} rapids below safe_z; {notes:#?}");
    assert_eq!(notes.len(), 2, "{notes:?}");
    for n in &notes {
        assert!(!n.contains("retracts fully"), "{n}");
    }
}

/// A DXF in mm with one circle of diameter 6 at (0, 0).
fn hole_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += "0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n3\n";
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The deep-hole case of D121 (the lead's point 2): one hole of 20 mm depth, pecked at 2 mm
/// with the 6 mm end mill, its drill operation linked `drill` (its retract), after a facing of
/// 0.5 mm linked `face` (`None`: no facing). Returns the drill operation's estimated seconds and
/// its file.
fn deep_hole(face: Option<&str>, drill: &str) -> (f64, String) {
    let dxf = hole_dxf();
    let hash = sha256::hex(&dxf);
    let job = commands::job::example_job_with(|v| {
        v["parts"] = json!([{ "id": "plate", "source": { "path": "plate.dxf", "sha256": hash, "format": "dxf" },
            "transform": [[1,0,0,50],[0,1,0,30],[0,0,1,20.5]] }]);
        let mut ops = Vec::new();
        if let Some(r) = face {
            ops.push(
                json!({ "id": "face", "tool": "flat6", "kind": { "facing": {} },
                "heights": { "bottom": -0.5 },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "linking": { "retract": r } }),
            );
        }
        ops.push(json!({ "id": "drill", "tool": "flat6",
            "kind": { "drill": { "cycle": { "peck": { "depth": 2 } } } },
            "heights": { "bottom": -20.0 },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "linking": { "retract": drill } }));
        v["setups"][0]["operations"] = json!(ops);
    });
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]);
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        v["value"]["report"]
    );
    let ops = v["value"]["cycle_time"]["ops"].as_array().unwrap();
    let s = ops
        .iter()
        .find(|o| o["op"] == "drill")
        .and_then(|o| o["seconds"].as_f64())
        .unwrap();
    (s, texts(&v).remove(0))
}

/// The cost of D121's descents for a deep hole in a `minimum` setup: every peck after the first
/// re-enters above the hole's rim and feeds down through the depth already drilled (the rim lies
/// within the tool's reach plus the clearance), at the plunge feed. Measured, not exempted:
/// the times go into the pull request, and the owner decides whether pecks need more.
#[test]
fn a_deep_holes_pecks_in_a_keep_down_setup_are_measured() {
    // 10 pecks of 2 mm.
    let (strict, f_strict) = deep_hole(Some("full"), "full");
    let (beside, f_beside) = deep_hole(Some("minimum"), "full");
    let (own, _) = deep_hole(Some("minimum"), "minimum");
    let (alone, _) = deep_hole(None, "minimum");
    eprintln!(
        "deep hole (20 mm, pecks of 2 mm, plunge 300 mm/min), drill op: strict setup {strict} s; \
         full beside a minimum facing {beside} s; minimum after a minimum facing {own} s; \
         minimum alone {alone} s"
    );
    // The strict setup's pecks descend at rapid into the hole; the keep-down setup's stop above
    // the rim (the facing's floor −0.5 plus 1.07).
    let descents = |t: &str| {
        moves(t)
            .windows(2)
            .filter(|w| w[1].0 && w[1].3 < w[0].3 && w[1].1 == 50.0)
            .map(|w| w[1].3)
            .collect::<Vec<f64>>()
    };
    let d = descents(&f_strict);
    assert_eq!(d.len(), 10, "{d:?}");
    assert!(d.iter().skip(1).all(|z| *z < -0.5), "{d:?}");
    let d = descents(&f_beside);
    assert_eq!(d.len(), 10, "{d:?}");
    assert!(d.iter().skip(1).all(|z| *z == 0.57), "{d:?}");
    assert!(beside > strict);
    // No canned cycle in any of them: drilling is plain moves.
    for t in [&f_strict, &f_beside] {
        for w in ["G73", "G81", "G82", "G83"] {
            assert!(!t.contains(w), "{w}");
        }
    }
}

/// The Z of the last move before the first line that starts with `prefix`.
fn z_before(program: &str, prefix: &str) -> Option<f64> {
    let at = program.lines().position(|l| l.starts_with(prefix))?;
    let head: Vec<&str> = program.lines().take(at).collect();
    moves(&head.join("\n")).last().map(|m| m.3)
}

/// Two `minimum` pockets with one tool (review B1 on #611): at a different spindle speed, the
/// first retracts to safe_z before the spindle changes and dwells; at the same speed it holds the
/// tool down for the second, with no spindle line in between.
#[test]
fn a_spindle_change_between_minimum_operations_happens_at_safe_z() {
    let two = |rpm: u32| {
        let mut j = job("minimum", "minimum");
        j["setups"][0]["operations"][1] = json!(
            { "id": "deeper", "tool": "flat6", "kind": { "pocket": {} },
              "heights": { "bottom": -4.0, "step_down": 1.5 },
              "feeds": { "rpm": rpm, "cut": 1200, "plunge": 300 },
              "linking": { "retract": "minimum" } });
        let v = run(&j);
        assert_eq!(
            v["value"]["report"]["pass"],
            json!(true),
            "{:#}",
            v["value"]["report"]
        );
        let files = texts(&v);
        assert_eq!(files.len(), 1);
        files.into_iter().next().unwrap()
    };
    let slower = two(9000);
    assert_eq!(z_before(&slower, "M3 S9000"), Some(5.0), "{slower}");
    let same = two(18000);
    assert_eq!(same.matches("M3 ").count(), 1, "{same}");
    assert_eq!(retracts_between_cuts(&same), 0, "{same}");
}

/// The oracle, not linking's own model, judges the lifts (review N5 on #611): the program of
/// both pockets with `minimum`, with every lift and descent over the stock's top (1.07: the
/// clearance 1 mm, the margin and the tolerance) lowered by 0.1 mm into the clearance, fails
/// with `rapid_contact` or `rapid_clearance` at one of the lowered lines.
#[test]
fn the_oracle_reports_a_lift_lowered_into_the_clearance() {
    let j = job("minimum", "minimum");
    let files = texts(&run(&j));
    assert!(files[0].contains("G0 Z1.07\n"), "{}", files[0]);
    let low = files[0].replace("G0 Z1.07\n", "G0 Z0.97\n");
    let lowered: Vec<u64> = low
        .lines()
        .enumerate()
        .filter(|(_, l)| *l == "G0 Z0.97")
        .map(|(k, _)| k as u64 + 1)
        .collect();
    let verify = |a: &str| {
        let mut ctx = ctx_with(&[
            ("j/plate.dxf", square_dxf()),
            ("j/job.json", serde_json::to_vec_pretty(&j).unwrap()),
            ("j/a.nc", a.as_bytes().to_vec()),
            ("j/b.nc", files[1].clone().into_bytes()),
        ]);
        Registry::new()
            .invoke(
                &mut ctx,
                "gcode.verify",
                json!({ "gcode": ["j/a.nc", "j/b.nc"], "tools": [1, 2], "path": "j/job.json" }),
            )
            .unwrap()
    };
    // The program as written passes.
    assert_eq!(verify(&files[0])["value"]["pass"], json!(true));
    let v = verify(&low);
    assert_eq!(v["value"]["pass"], json!(false));
    let found: Vec<(String, u64)> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == json!("error"))
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                d["location"]["line"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert!(
        found
            .iter()
            .any(|(c, l)| (c == "rapid_contact" || c == "rapid_clearance")
                && (lowered.contains(l) || lowered.contains(&(l - 1)))),
        "{found:?} at {lowered:?}"
    );
}

/// `job(minimum, minimum)` with safe_z 40 and a machine-frame fixture: the box from `min` to
/// `max` in the WCS, given in machine coordinates through the generic machine's G54 origin
/// (150, 150, −40).
fn with_machine_fixture(min: [f64; 3], max: [f64; 3]) -> Value {
    let mut j = job("minimum", "minimum");
    j["setups"][0]["clearance"] = json!({ "plane": { "safe_z": 40.0 } });
    let m = |p: [f64; 3]| json!([p[0] + 150.0, p[1] + 150.0, p[2] - 40.0]);
    j["setups"][0]["fixtures"] = json!([{ "name": "tower", "frame": "machine",
        "shape": { "box": { "min": m(min), "max": m(max) } } }]);
    j
}

/// Review B3 on #611 with D123: a machine-frame fixture taller than the stock (its top at +35 in
/// the WCS, far from the pocket) holds the holder faces of both tools, which have no holder
/// data, `c` and the margin above it: no rapid below safe_z comes lower than 35 + 1.07 less the
/// stickout (30 for the 6 mm tool, 20 for the 2 mm one). The program passes the oracle.
#[test]
fn a_machine_frame_fixture_taller_than_the_stock_holds_the_holder_faces_above_it() {
    let v = run(&with_machine_fixture(
        [90.0, 90.0, -21.0],
        [95.0, 95.0, 35.0],
    ));
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        v["value"]["report"]
    );
    let files = texts(&v);
    assert_eq!(files.len(), 2);
    for (f, stickout) in files.iter().zip([30.0, 20.0]) {
        let lowest = moves(f)
            .into_iter()
            .filter(|m| m.0 && m.3 < 40.0)
            .map(|m| m.3)
            .fold(f64::INFINITY, f64::min);
        assert!(lowest < 40.0, "some rapid stays low");
        assert!(
            lowest + stickout >= 35.0 + 1.0 + 0.05,
            "the holder face at {} under the tower's top 35",
            lowest + stickout
        );
    }
}

/// Review B3 on #611: a low machine-frame fixture just outside the pocket's wall (y 46 to 47,
/// top +0.5) keeps every rapid below safe_z whose dog-leg box, grown by the tool's radius and
/// `c`, meets it at least `c` above its top.
#[test]
fn a_machine_frame_fixture_beside_the_wall_keeps_the_clearance() {
    let (lo, hi) = ([30.0, 46.0, -21.0], [70.0, 47.0, 0.5]);
    let v = run(&with_machine_fixture(lo, hi));
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{:#}",
        v["value"]["report"]
    );
    let files = texts(&v);
    let mut near = 0;
    for (f, reach) in files.iter().zip([3.0, 1.5]) {
        let g = reach + 1.0;
        let m = moves(f);
        for w in m.windows(2) {
            let (a, b) = (w[0], w[1]);
            if !b.0 || b.3 >= 40.0 || b.3 > a.3 {
                continue;
            }
            let meets = a.1.min(b.1) - g <= hi[0]
                && a.1.max(b.1) + g >= lo[0]
                && a.2.min(b.2) - g <= hi[1]
                && a.2.max(b.2) + g >= lo[1];
            if meets {
                near += 1;
                assert!(
                    a.3.min(b.3) >= hi[2] + 1.0,
                    "rapid {a:?} -> {b:?} within the clearance of the fixture"
                );
            }
        }
    }
    assert!(near > 0, "some rapid passes the fixture");
}
