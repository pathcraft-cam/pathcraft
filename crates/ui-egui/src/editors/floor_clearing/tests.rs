//! M5.8: the flat-bottom carving's editor preset: the allowance from the bit and the floor, why
//! the buttons cannot be used, and the pockets added before the carving through their editors.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::workspace::Selection;

const JOB: &str = include_str!("../../../../../corpus/25-vcarve-flat-drawing/job.json");
const DXF: &[u8] = include_bytes!("../../../../../corpus/25-vcarve-flat-drawing/part.dxf");
const STL: &[u8] = include_bytes!("../../../../../corpus/25-vcarve-flat-drawing/part.stl");

fn corpus() -> Value {
    serde_json::from_str(JOB).unwrap()
}

fn carve(job: &Value) -> Value {
    job["setups"][0]["operations"][2].clone()
}

#[test]
fn the_allowance_is_the_depth_times_the_half_angle_tangent_rounded_up() {
    assert_eq!(wall_allowance(2.0, 90.0), Some(2.0));
    // 2 · tan 30° = 1.1547…: up, never down into the wall.
    assert_eq!(wall_allowance(2.0, 60.0), Some(1.155));
    assert_eq!(wall_allowance(1.0, 60.0), Some(0.578));
    for (depth, angle) in [
        (0.0, 90.0),
        (-1.0, 90.0),
        (f64::NAN, 90.0),
        (2.0, 0.0),
        (2.0, 180.0),
        (2.0, f64::INFINITY),
    ] {
        assert_eq!(wall_allowance(depth, angle), None, "{depth} {angle}");
    }
}

#[test]
fn the_floor_is_worked_out_from_the_saved_carving_or_says_why_not() {
    let job = corpus();
    let op = carve(&job);
    assert_eq!(
        floor_of(&job, &op, Some(0.0)),
        Ok(Floor {
            bottom: -2.0,
            depth: 2.0,
            allowance: 2.0,
        })
    );
    let why = |op: &Value, top: Option<f64>| floor_of(&job, op, top).unwrap_err();
    assert!(why(&op, None).contains("stock top is not known"));
    let mut off = op.clone();
    off["kind"]["vcarve"] = json!({});
    assert!(why(&off, Some(0.0)).contains("Flat bottom"));
    let mut no_bottom = op.clone();
    no_bottom["heights"] = json!({});
    assert!(why(&no_bottom, Some(0.0)).contains("Bottom"));
    let mut flat_tool = op.clone();
    flat_tool["tool"] = json!("flat3");
    assert!(why(&flat_tool, Some(0.0)).contains("not a V-bit"));
    assert!(why(&op, Some(-3.0)).contains("not below the stock top"));
    // A Top of its own is the floor's reference (the validator judges it).
    let mut top = op.clone();
    top["heights"]["top"] = json!(1.0);
    assert_eq!(floor_of(&job, &top, None).map(|f| f.allowance), Ok(3.0));
}

#[test]
fn the_pockets_take_the_largest_and_the_smallest_flat_end_mill() {
    let job = corpus();
    let op = carve(&job);
    let floor = floor_of(&job, &op, Some(0.0)).unwrap();
    let clear = pocket_preset(&job, &op, &floor, false);
    assert_eq!(clear.before, "carve");
    assert_eq!(clear.template["tool"], "flat3");
    assert_eq!(clear.template["kind"], json!({ "pocket": {} }));
    assert_eq!(
        clear.template["heights"],
        json!({ "bottom": -2.0, "allowance_xy": 2.0 })
    );
    assert_eq!(clear.template["geometry"], op["geometry"]);
    let corners = pocket_preset(&job, &op, &floor, true);
    assert_eq!(corners.template["tool"], "flat1");
    assert_eq!(
        corners.template["kind"],
        json!({ "pocket": { "rest": true } })
    );
}

/// Corpus 25 without its two pockets, open, the carving's editor shown.
fn carving_alone() -> Harness<'static, Shell> {
    let mut job = corpus();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.drain(0..2);
    let mut host = MemHost::default();
    host.files
        .insert("/w/job.json".into(), job.to_string().into_bytes());
    host.files.insert("/w/part.dxf".into(), DXF.to_vec());
    host.files.insert("/w/part.stl".into(), STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation carve");
    h
}

fn ops(h: &Harness<'_, Shell>) -> Vec<Value> {
    h.state().job().unwrap()["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .clone()
}

fn add_pocket(h: &mut Harness<'_, Shell>, button: &str) {
    let mut s = Script::new(h);
    s.click(button);
    assert_eq!(
        s.h.state().ws.selection,
        Selection::NewOp("pocket".to_owned())
    );
    s.type_into("Spindle (rpm)", "18000");
    s.type_into("Cut feed (mm/min)", "400");
    s.type_into("Plunge feed (mm/min)", "100");
    s.click("Add the operation");
}

#[test]
fn the_carvings_editor_adds_its_floor_pockets_before_it() {
    let mut h = carving_alone();
    h.get_by_label_contains("with Allowance XY 2 mm");
    add_pocket(&mut h, CLEARING);
    let after = ops(&h);
    assert_eq!(after.len(), 2);
    assert_eq!(after[1]["id"], "carve");
    let clear = &after[0];
    assert_eq!(clear["tool"], "flat3");
    // The engine writes the pocket's defaults.
    assert_ne!(clear["kind"]["pocket"]["rest"], true);
    assert_eq!(clear["heights"]["bottom"], -2.0);
    assert_eq!(clear["heights"]["allowance_xy"], 2.0);
    assert_eq!(clear["geometry"]["part"], "drawing");
    assert_eq!(
        h.state().ws.selection,
        Selection::Op(clear["id"].as_str().unwrap().to_owned())
    );

    Script::new(&mut h).click("Operation carve");
    add_pocket(&mut h, CORNERS);
    let after = ops(&h);
    assert_eq!(after.len(), 3);
    assert_eq!(after[0]["id"], clear["id"]);
    assert_eq!(after[2]["id"], "carve");
    assert_eq!(after[1]["tool"], "flat1");
    assert_eq!(after[1]["kind"]["pocket"]["rest"], true);
    assert_eq!(after[1]["heights"]["allowance_xy"], 2.0);

    // Each pocket is one undo step.
    Script::new(&mut h).click("Undo");
    assert_eq!(ops(&h).len(), 2);
}

#[test]
fn another_new_operation_drops_the_preset() {
    let mut h = carving_alone();
    Script::new(&mut h).click(CLEARING);
    assert!(h.state().ws.new_op_preset.is_some());
    let mut s = Script::new(&mut h);
    s.click("Toolpaths");
    s.click("Add pocket");
    assert!(s.h.state().ws.new_op_preset.is_none());
    // The plain new pocket's form: no Bottom from the carving.
    assert_eq!(
        s.h.state().ws.forms["new-op"]
            .values
            .get("/heights/bottom")
            .map(String::as_str),
        Some("")
    );
}

#[test]
fn the_carvings_editor_shows_only_what_a_carving_reads() {
    use crate::editors::OpContext;
    use crate::editors::op_fields;
    let labels = |ctx: &OpContext| {
        let mut out = Vec::new();
        crate::form::walk(&op_fields("vcarve", ctx), false, &mut |f, _| {
            out.push(f.label.clone())
        });
        out
    };
    let plain = labels(&OpContext::default());
    for shown in [
        "Tool",
        "Selection",
        "Flat bottom",
        "Bottom (mm)",
        "Step down (mm)",
        "Retract",
    ] {
        assert!(plain.iter().any(|l| l == shown), "{shown}: {plain:?}");
    }
    // The validator refuses these on a carving (`unsupported`), so they are not offered.
    for hidden in [
        "Entry",
        "Lead-in",
        "Lead-out",
        "Top (mm)",
        "Allowance XY (mm)",
        "Allowance Z (mm)",
        "Ramp feed (mm/min)",
        ROW,
    ] {
        assert!(!plain.iter().any(|l| l == hidden), "{hidden}: {plain:?}");
    }
    let job = corpus();
    let floor = floor_of(&job, &carve(&job), Some(0.0));
    let with_row = labels(&OpContext {
        floor_clearing: Some(row(&floor, Units::Mm)),
        ..OpContext::default()
    });
    assert!(with_row.iter().any(|l| l == ROW));
}

#[test]
fn the_buttons_say_why_they_cannot_be_used() {
    let field = row(
        &Err("Turn on Flat bottom and apply it first".into()),
        Units::Mm,
    );
    let Kind::Buttons(buttons) = &field.kind else {
        panic!("{:?}", field.kind)
    };
    assert_eq!(buttons.len(), 2);
    for b in buttons {
        assert_eq!(
            b.why_not.as_deref(),
            Some("Turn on Flat bottom and apply it first")
        );
    }
}
