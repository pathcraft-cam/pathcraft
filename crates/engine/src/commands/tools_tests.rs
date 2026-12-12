//! Tests of `tools.load`, `tools.check` (M2b.25) and `tools.save` (M2d.7), and of the demo tools' numbers against
//! their sources: every preset is worked out again here from the handbooks' values and the
//! formulas of `pathcraft_job`'s `demo_tools` module.

use crate::Registry;
use crate::code;
use crate::tests::ctx_with;
use pathcraft_job::Machine;
use pathcraft_job::Material;
use pathcraft_tool::Cutter;
use serde_json::Value;
use serde_json::json;

fn call(id: &str, files: &[(&str, Vec<u8>)], params: Value) -> Result<Value, crate::CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(&mut ctx, id, params)
}

#[test]
fn load_without_a_library_gives_the_demo_tools() {
    let v = call("tools.load", &[], json!({})).unwrap();
    assert_eq!(v["value"]["demo"], json!(true));
    assert_eq!(v["diagnostics"][0]["code"], json!(code::DEMO_TOOLS));
    assert_eq!(v["diagnostics"][0]["severity"], json!("info"));
    let lib = &v["value"]["library"];
    assert_eq!(lib["schema"], json!("pathcraft.tools/1"));
    assert!(
        lib["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["demo"] == json!(true))
    );
    // The text is the library as a file, which reads back as the same library.
    let text = v["value"]["text"].as_str().unwrap();
    let again = call(
        "tools.load",
        &[],
        json!({ "text": text, "name": "tools.json" }),
    )
    .unwrap();
    assert_eq!(again["value"]["library"], *lib);
    assert_eq!(again["value"]["demo"], json!(false));
    assert_eq!(again["value"]["text"], v["value"]["text"]);
}

#[test]
fn load_reads_a_path_through_the_host() {
    let text = pathcraft_job::demo_library().to_json();
    let v = call(
        "tools.load",
        &[("lib/tools.json", text.clone().into_bytes())],
        json!({ "path": "lib/tools.json" }),
    )
    .unwrap();
    assert_eq!(v["value"]["text"], json!(text));
    let e = call("tools.load", &[], json!({ "path": "gone.json" })).unwrap_err();
    assert_eq!(e.code, code::IO);
    let big = vec![b' '; pathcraft_job::MAX_LIBRARY_BYTES + 1];
    let e = call(
        "tools.load",
        &[("big.json", big)],
        json!({ "path": "big.json" }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
    assert_eq!(e.diagnostics[0].code, "too_large");
    let e = call(
        "tools.load",
        &[("bin.json", vec![0xff, 0xfe])],
        json!({ "path": "bin.json" }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
}

/// A malformed, wrong-schema or oversized text is an error with each problem in the named
/// file, never a panic.
#[test]
fn malformed_libraries_are_located_errors() {
    for (text, problem) in [
        ("{ not json".to_owned(), "parse"),
        ("[]".to_owned(), "parse"),
        (
            r#"{"schema": "pathcraft.recent/1", "files": []}"#.to_owned(),
            "schema_version",
        ),
        (
            format!(
                r#"{{"schema": "pathcraft.tools/1", "tools": [], "x": "{}"}}"#,
                "y".repeat(pathcraft_job::MAX_LIBRARY_BYTES)
            ),
            "too_large",
        ),
    ] {
        let e = call(
            "tools.load",
            &[],
            json!({ "text": text, "name": "tools.json" }),
        )
        .unwrap_err();
        assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
        assert_eq!(e.diagnostics[0].code, problem);
        match &e.diagnostics[0].location {
            Some(crate::Location::File { path, .. }) => assert_eq!(path, "tools.json"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn check_points_into_the_library_param() {
    let mut lib = serde_json::to_value(pathcraft_job::demo_library()).unwrap();
    lib["tools"][1]["presets"][0]["cut"] = json!(-1);
    let e = call("tools.check", &[], json!({ "library": lib })).unwrap_err();
    assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
    assert_eq!(
        e.location,
        Some(crate::Location::Param {
            pointer: "/library/tools/1/presets/0/cut".into()
        })
    );
    lib["tools"][1]["presets"][0]["cut"] = json!(1000);
    let v = call("tools.check", &[], json!({ "library": lib })).unwrap();
    assert_eq!(v["value"]["demo"], json!(false));
}

/// `tools.save` (M2d.7) writes the library as `tools.check` hands it out, through the host;
/// `tools.load` reads the file back as the same library (an export and its import).
#[test]
fn save_writes_a_library_that_loads_back() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[]);
    let mut lib = serde_json::to_value(pathcraft_job::demo_library()).unwrap();
    // A tool without a T number, another with one of a second tool's.
    lib["tools"][0]["tool"]
        .as_object_mut()
        .unwrap()
        .remove("number");
    lib["tools"][2]["tool"]["number"] = json!(2);
    let checked = r
        .invoke(&mut ctx, "tools.check", json!({ "library": lib }))
        .unwrap();
    let saved = r
        .invoke(
            &mut ctx,
            "tools.save",
            json!({ "library": lib, "path": "out/my-tools.json" }),
        )
        .unwrap();
    let text = checked["value"]["text"].as_str().unwrap();
    assert_eq!(saved["value"]["path"], json!("out/my-tools.json"));
    assert_eq!(saved["value"]["bytes"], json!(text.len()));
    assert_eq!(saved["value"]["tools"], json!(7));
    assert_eq!(
        saved["value"]["sha256"],
        json!(crate::sha256::hex(text.as_bytes()))
    );
    let back = r
        .invoke(
            &mut ctx,
            "tools.load",
            json!({ "path": "out/my-tools.json" }),
        )
        .unwrap();
    assert_eq!(back["value"]["text"], json!(text));
    assert_eq!(back["value"]["library"], checked["value"]["library"]);
    assert!(back["value"]["library"]["tools"][0]["tool"]["number"].is_null());
}

/// A library with a problem is not written: the error points into the param, and the file
/// is not there.
#[test]
fn save_refuses_a_bad_library_and_writes_nothing() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[]);
    let mut lib = serde_json::to_value(pathcraft_job::demo_library()).unwrap();
    lib["tools"][1]["tool"]["cutter"]["d"] = json!(-1);
    let e = r
        .invoke(
            &mut ctx,
            "tools.save",
            json!({ "library": lib, "path": "bad.json" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_TOOL_LIBRARY);
    assert_eq!(
        e.location,
        Some(crate::Location::Param {
            pointer: "/library/tools/1/tool/cutter/d".into()
        })
    );
    let e = r
        .invoke(&mut ctx, "tools.load", json!({ "path": "bad.json" }))
        .unwrap_err();
    assert_eq!(e.code, code::IO);
}

// ---------------------------------------------------------------------------------------------
// The demo presets against their sources.

/// One preset's source values, in the handbooks' units.
struct Source {
    material: Material,
    /// The cutting speed range for a carbide end mill (sfpm).
    vc_sfpm: (f64, f64),
    /// The chip load per tooth (in).
    fz_in: f64,
    /// The cutting speed of a high-speed steel twist drill (sfpm), the low end of the range.
    drill_sfpm: f64,
}

/// TC 9-524 Table 8-1 (aluminum, end milling, high-speed steel 400 to 1,000 sfpm; carbide
/// +100 %), Table 8-3 (end mills, aluminum, carbide 0.003 to 0.010 in: the low end), Table
/// 4-4 (aluminum 300 sfpm); NAVEDTRA 12204-A chapter 3 (plastics: carbide 500 to 1,500 fpm,
/// high-speed steel 200 to 500 fpm) and Table 7-4 (end mills, plastic, 0.007 in).
fn sources() -> Vec<Source> {
    vec![
        Source {
            material: Material::Aluminium,
            vc_sfpm: (2.0 * 400.0, 2.0 * 1000.0),
            fz_in: 0.003,
            drill_sfpm: 300.0,
        },
        Source {
            material: Material::Plastic {
                kind: Some("acrylic".into()),
            },
            vc_sfpm: (500.0, 1500.0),
            fz_in: 0.007,
            drill_sfpm: 200.0,
        },
    ]
}

/// TC 9-524 Table 4-4: feed per revolution of a 1/4-in twist drill (in).
const DRILL_FEED_QUARTER_IN: f64 = 0.005;
const MM_PER_IN: f64 = 25.4;
const M_PER_FT: f64 = 0.3048;

#[test]
fn demo_presets_follow_their_sources() {
    let machines: Vec<Machine> = [
        include_str!("../../../../machines/generic-grbl-300x300.json"),
        include_str!("../../../../machines/generic-linuxcnc-400x300.json"),
    ]
    .iter()
    .map(|t| Machine::from_json(t).unwrap())
    .collect();
    // The least spindle speed every generic machine reaches.
    let n_min = machines
        .iter()
        .map(|m| m.spindle.min_rpm)
        .fold(0.0, f64::max);
    assert_eq!(n_min, 8000.0);
    let pi = std::f64::consts::PI;
    let lib = pathcraft_job::demo_library();
    let mut checked = 0;
    for t in &lib.tools {
        let d = t.tool.cutter.diameter();
        if t.presets.is_empty() {
            // The cone kinds: the sources give no chip loads for them (the module note).
            if t.tool.cutter.included_angle().is_some() {
                continue;
            }
            // The tables' smallest cutter is 1/4 in: smaller tools get no preset.
            assert!(d < 0.25 * MM_PER_IN, "{}", t.id);
            continue;
        }
        assert_eq!(d, 0.25 * MM_PER_IN, "{}", t.id);
        assert_eq!(t.tool.flutes, 2);
        let z = f64::from(t.tool.flutes);
        assert_eq!(t.presets.len(), sources().len(), "{}", t.id);
        for s in sources() {
            let p = t
                .presets
                .iter()
                .find(|p| p.material.as_ref() == Some(&s.material))
                .unwrap_or_else(|| panic!("{}: {:?}", t.id, s.material));
            // n = Vc · 1000 / (π · D), the low end of the range, raised to the machines' least
            // speed; the cutting speed that gives stays inside the source's range.
            let vc = s.vc_sfpm.0 * M_PER_FT;
            let rpm = (vc * 1000.0 / (pi * d)).max(n_min).floor();
            assert_eq!(p.rpm, rpm, "{} {:?} rpm", t.id, s.material);
            // (Rounded down to a whole rpm, so within one rpm of the range's low end.)
            let vc_used = pi * d * rpm / 1000.0 / M_PER_FT;
            let vc_next = pi * d * (rpm + 1.0) / 1000.0 / M_PER_FT;
            assert!(
                vc_next >= s.vc_sfpm.0 && vc_used <= s.vc_sfpm.1,
                "{} {:?}: {vc_used} sfpm",
                t.id,
                s.material
            );
            // vf = n · z · fz.
            assert_eq!(
                p.cut,
                (rpm * z * s.fz_in * MM_PER_IN).floor(),
                "{} cut",
                t.id
            );
            // The plunge: a twist drill's advance, its rpm times its feed per revolution.
            let drill_rpm = s.drill_sfpm * M_PER_FT * 1000.0 / (pi * d);
            assert_eq!(
                p.plunge,
                (drill_rpm * DRILL_FEED_QUARTER_IN * MM_PER_IN).floor(),
                "{} plunge",
                t.id
            );
            // The format's defaults for an operation that leaves them empty.
            assert_eq!(
                p.step_down,
                pathcraft_strategy::facing::DEFAULT_STEP_DOWN * d
            );
            assert_eq!(p.step_over, pathcraft_job::POCKET_STEPOVER * d);
            assert!(p.demo);
            // Every preset runs on every generic machine.
            for m in &machines {
                assert!(
                    p.rpm >= m.spindle.min_rpm && p.rpm <= m.spindle.max_rpm,
                    "{}",
                    m.id
                );
                assert!(p.cut <= m.feeds.max_cut, "{}", m.id);
                assert!(p.plunge <= m.feeds.max_plunge, "{}", m.id);
            }
            assert!(p.step_down < t.tool.flute_length);
            checked += 1;
        }
        // The ball and bull-nose get the flat end mill's presets (the module note says why).
        if !matches!(t.tool.cutter, Cutter::Flat { .. }) {
            let flat = lib
                .tools
                .iter()
                .find(|f| matches!(f.tool.cutter, Cutter::Flat { d: fd } if fd == d));
            assert_eq!(flat.map(|f| &f.presets), Some(&t.presets));
        }
    }
    assert_eq!(checked, 6);
}
