//! M2l.18 (D155, D164): the helix a new pocket or roughing starts with, its values, `op.add`
//! writing it, and its fallback to a plunge per area.

use super::*;
use crate::Ctx;
use crate::Registry;
use crate::sha256;
use crate::tests::MemHost;
use pathcraft_job::Machine;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn tool(extra: Value) -> Tool {
    let mut t = json!({
        "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 },
        "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
        "flutes": 2, "center_cutting": true
    });
    if let (Some(o), Some(e)) = (t.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    serde_json::from_value(t).unwrap()
}

#[test]
fn the_helix_follows_the_tool() {
    // A Ø 6 tool: r 1.5 at 3°.
    assert_eq!(
        helix(&tool(json!({}))),
        Some(Entry::Helix {
            r: 1.5,
            angle: 3.0,
            or_plunge: true
        })
    );
    // A ramp limit of 2° is the angle; a measured diameter is the tool's.
    assert_eq!(
        helix(&tool(json!({ "max_ramp_angle": 2.0, "measured_d": 5.0 }))),
        Some(Entry::Helix {
            r: 1.25,
            angle: 2.0,
            or_plunge: true
        })
    );
    // A tool that may not ramp.
    assert_eq!(helix(&tool(json!({ "center_cutting": false }))), None);
    assert_eq!(helix(&tool(json!({ "max_ramp_angle": 0.0 }))), None);
}

#[test]
fn a_pocket_and_a_plain_roughing_take_the_helix() {
    assert!(takes_helix(&json!({ "pocket": {} })));
    assert!(takes_helix(&json!({ "zlevel": { "stepover": 0.4 } })));
    assert!(!takes_helix(&json!({ "zlevel": { "adaptive": {} } })));
    for kind in [
        json!({ "adaptive": {} }),
        json!({ "profile": {} }),
        json!({ "facing": {} }),
        json!("pocket"),
        json!({ "pocket": {}, "profile": {} }),
    ] {
        assert!(!takes_helix(&kind), "{kind}");
    }
}

/// A DXF in mm with a closed LWPOLYLINE through each of `loops`.
fn dxf_loops(loops: &[&[(f64, f64)]]) -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for pts in loops {
        t += &format!("0\nLWPOLYLINE\n8\n0\n90\n{}\n70\n1\n", pts.len());
        for (x, y) in *pts {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The example block job open in a session, its drawing two areas 1 mm below the stock top: a
/// 30 mm square, with room for the helix of the Ø 6 tool, and a 7 mm wide slot, whose 1 mm wide
/// tool-centre zone has none. Its operations are `ops`.
fn two_areas(ops: Value) -> Ctx {
    let square: &[(f64, f64)] = &[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)];
    let slot: &[(f64, f64)] = &[(40.0, 0.0), (47.0, 0.0), (47.0, 30.0), (40.0, 30.0)];
    let dxf = dxf_loops(&[square, slot]);
    let job = crate::commands::job::example_job_with(|v| {
        v["parts"] = json!([{
            "id": "areas",
            "source": { "path": "areas.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
            "transform": [[1, 0, 0, 20], [0, 1, 0, 15], [0, 0, 1, 20]]
        }]);
        v["setups"][0]["operations"] = ops.clone();
    });
    let host = MemHost::default();
    host.0.borrow_mut().insert("j/areas.dxf".into(), dxf);
    host.0
        .borrow_mut()
        .insert("j/job.json".into(), serde_json::to_vec(&job).unwrap());
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]));
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
        .unwrap();
    ctx
}

fn pocket(entry: Option<Value>) -> Value {
    let mut op = json!({
        "id": "pocket", "tool": "flat6", "kind": { "pocket": {} },
        "heights": { "bottom": -2.0 },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
    });
    if let Some(e) = entry {
        op["linking"] = json!({ "entry": e });
    }
    op
}

fn run(ctx: &mut Ctx) -> Result<Value, crate::CommandError> {
    Registry::new().invoke(ctx, "job.run", json!({ "session": true }))
}

fn codes(v: &Value) -> Vec<String> {
    v["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["code"].as_str().map(str::to_owned))
        .collect()
}

/// `op.add` writes the helix into a new pocket that names no entry; planned on two areas, the
/// square is entered on the helix and the narrow slot with a plunge and the info; the program
/// passes the verifier.
#[test]
fn op_add_writes_the_helix_and_a_narrow_area_plunges() {
    let mut ctx = two_areas(json!([]));
    Registry::new()
        .invoke(&mut ctx, "op.add", json!({ "op": pocket(None) }))
        .unwrap();
    let job = Registry::new()
        .invoke(&mut ctx, "job.get", json!({}))
        .unwrap();
    assert_eq!(
        job["value"]["job"]["setups"][0]["operations"][0]["linking"]["entry"],
        json!({ "helix": { "r": 1.5, "angle": 3.0, "or_plunge": true } })
    );
    let v = run(&mut ctx).unwrap();
    let plunged: Vec<&Value> = v["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == pathcraft_linking::HELIX_PLUNGED)
        .collect();
    // The slot, at each of its levels; never the square.
    assert!(!plunged.is_empty(), "{}", v["diagnostics"]);
    for d in &plunged {
        assert_eq!(d["severity"], "info");
        let m = d["message"].as_str().unwrap_or_default();
        assert!(
            m.starts_with("the area entered at (63.") && m.contains("needs 3 mm"),
            "{m}"
        );
    }
    assert_eq!(
        v["value"]["report"]["pass"],
        json!(true),
        "{}",
        v["value"]["report"]
    );

    // An entry the operation names is kept; a facing takes none.
    let mut ctx = two_areas(json!([]));
    Registry::new()
        .invoke(
            &mut ctx,
            "op.add",
            json!({ "op": pocket(Some(json!("plunge"))) }),
        )
        .unwrap();
    let face = json!({ "tool": "flat6", "kind": { "facing": {} },
                       "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 } });
    Registry::new()
        .invoke(&mut ctx, "op.add", json!({ "op": face }))
        .unwrap();
    let job = Registry::new()
        .invoke(&mut ctx, "job.get", json!({}))
        .unwrap();
    let ops = &job["value"]["job"]["setups"][0]["operations"];
    assert_eq!(ops[0]["linking"]["entry"], json!("plunge"));
    // The facing: the format's default, written out by `job.get`.
    assert_eq!(ops[1]["linking"]["entry"], json!("plunge"), "{}", ops[1]);
}

/// A job written before: its pocket's helix without `or_plunge` keeps the error where the slot
/// has no room, as before; its pocket without an entry still plunges.
#[test]
fn an_existing_jobs_entry_is_unchanged() {
    let mut ctx = two_areas(json!([pocket(Some(
        json!({ "helix": { "r": 1.5, "angle": 3.0 } })
    ))]));
    let e = run(&mut ctx).unwrap_err();
    assert!(e.message.contains("(use a ramp)"), "{e:?}");
    let mut ctx = two_areas(json!([pocket(None)]));
    let v = run(&mut ctx).unwrap();
    assert!(
        !codes(&v).contains(&"helix_plunged".to_owned()),
        "{:?}",
        codes(&v)
    );
}
