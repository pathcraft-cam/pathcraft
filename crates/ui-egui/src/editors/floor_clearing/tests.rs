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

const JOB: &str = include_str!("../../../../../corpus/32-vcarve-flat-drawing/job.json");
const DXF: &[u8] = include_bytes!("../../../../../corpus/32-vcarve-flat-drawing/part.dxf");
const STL: &[u8] = include_bytes!("../../../../../corpus/32-vcarve-flat-drawing/part.stl");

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
    // A start depth (M5.38) moves the walls: the allowance is the floor's depth less it.
    let mut started = op.clone();
    started["kind"]["vcarve"]["start_depth"] = json!(0.5);
    assert_eq!(
        floor_of(&job, &started, Some(0.0)),
        Ok(Floor {
            bottom: -2.0,
            depth: 2.0,
            allowance: 1.5,
        })
    );
    started["kind"]["vcarve"]["start_depth"] = json!(2.0);
    assert!(why(&started, Some(0.0)).contains("not below the Start depth"));
}

/// The corner pocket's end mill for the carving (operation 2) of `job`.
fn corner(job: &Value) -> Result<String, String> {
    let ops = job["setups"][0]["operations"].as_array().unwrap().clone();
    corner_tool(job, &ops, 2)
}

/// The job's flat end mills: all of them, largest first, for the clearing pocket; the smallest
/// for the corners, only when it is smaller than the clearing pocket's (the largest without
/// one); never another kind of tool.
#[test]
fn the_pockets_take_flat_end_mills_or_say_why_not() {
    let job = corpus();
    assert_eq!(
        clearing_tools(&job),
        Ok(vec!["flat3".into(), "flat1".into()])
    );
    assert_eq!(corner(&job), Ok("flat1".into()));
    // Only the V-bit: neither pocket, not the V-bit (review of #340, 4a).
    let mut vbit_only = job.clone();
    vbit_only["tools"].as_array_mut().unwrap().truncate(1);
    assert!(
        clearing_tools(&vbit_only)
            .unwrap_err()
            .contains("no flat end mill")
    );
    assert!(corner(&vbit_only).unwrap_err().contains("no flat end mill"));
    // One end mill (or two alike): the clearing pocket, no corner pocket (4c).
    let mut one = job.clone();
    one["tools"].as_array_mut().unwrap().truncate(2);
    assert_eq!(clearing_tools(&one), Ok(vec!["flat3".into()]));
    assert!(corner(&one).unwrap_err().contains("smaller"));
    let mut alike = job.clone();
    alike["tools"][2]["tool"]["cutter"]["d"] = json!(3.0);
    assert!(corner(&alike).is_err());
    let row_of = |job: &Value| {
        let field = row(job, 0, 2, &floor_of(job, &carve(job), Some(0.0)), Units::Mm);
        let Kind::Buttons(b) = field.kind else {
            panic!()
        };
        b.into_iter()
            .map(|b| b.why_not.is_some())
            .collect::<Vec<_>>()
    };
    // The second review of #340, 4: compared with the tool the clearing pocket took, not the
    // job's largest. With a 6 mm end mill in the job and the clearing pocket on the 1 mm one,
    // no smaller one is left for the corners.
    let mut six = job.clone();
    let mut t = six["tools"][1].clone();
    t["id"] = json!("flat6");
    t["tool"]["number"] = json!(9);
    t["tool"]["cutter"]["d"] = json!(6.0);
    six["tools"].as_array_mut().unwrap().push(t);
    assert_eq!(corner(&six), Ok("flat1".into()));
    six["setups"][0]["operations"][0]["tool"] = json!("flat1");
    assert!(corner(&six).unwrap_err().contains("clearing pocket's"));
    // Without a clearing pocket yet: smaller than the job's largest.
    let mut bare = six.clone();
    bare["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .drain(0..2);
    let ops = bare["setups"][0]["operations"].as_array().unwrap().clone();
    assert_eq!(corner_tool(&bare, &ops, 0), Ok("flat1".into()));
    assert_eq!(row_of(&job), vec![false, false]);
    assert_eq!(row_of(&one), vec![false, true]);
    assert_eq!(row_of(&vbit_only), vec![true, true]);
}

/// A clearing pocket goes before the rest pockets right before the carving, a corner pocket
/// right before the carving (4d), whatever order they are added in.
#[test]
fn the_clearing_pocket_goes_before_the_corner_pockets() {
    let op = |id: &str, kind: Value| json!({ "id": id, "kind": kind });
    let rest = || json!({ "pocket": { "rest": true } });
    let ops = vec![
        op("face", json!({ "facing": {} })),
        op("c1", rest()),
        op("c2", rest()),
        op("carve", json!({ "vcarve": { "flat_bottom": true } })),
    ];
    assert_eq!(place_before(&ops, 3, false).as_deref(), Some("c1"));
    assert_eq!(place_before(&ops, 3, true).as_deref(), Some("carve"));
    let alone = vec![op("carve", json!({ "vcarve": {} }))];
    assert_eq!(place_before(&alone, 0, false).as_deref(), Some("carve"));
    assert_eq!(place_before(&alone, 3, false), None);
}

#[test]
fn the_pocket_is_the_carvings_floor_with_the_tool_given() {
    let job = corpus();
    let op = carve(&job);
    let floor = floor_of(&job, &op, Some(0.0)).unwrap();
    let clear = pocket_preset(&op, &floor, "flat3", false, "carve".into());
    assert_eq!(clear.before, "carve");
    assert_eq!(clear.template["tool"], "flat3");
    assert_eq!(clear.template["kind"], json!({ "pocket": {} }));
    assert_eq!(
        clear.template["heights"],
        json!({ "bottom": -2.0, "allowance_xy": 2.0 })
    );
    assert_eq!(clear.template["geometry"], op["geometry"]);
    let corners = pocket_preset(&op, &floor, "flat1", true, "carve".into());
    assert_eq!(corners.template["tool"], "flat1");
    assert_eq!(
        corners.template["kind"],
        json!({ "pocket": { "rest": true } })
    );
}

/// Corpus 32 without its two pockets, open, the carving's editor shown.
fn carving_alone() -> Harness<'static, Shell> {
    carving_alone_with(|_| {})
}

/// [`carving_alone`] with the job changed by `edit` first.
fn carving_alone_with(edit: impl Fn(&mut Value)) -> Harness<'static, Shell> {
    let mut job = corpus();
    edit(&mut job);
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.drain(0..2);
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        job.to_string().into_bytes(),
    );
    host.files
        .insert(crate::abs!("/w/part.dxf").into(), DXF.to_vec());
    host.files
        .insert(crate::abs!("/w/part.stl").into(), STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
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
        floor_clearing: Some(row(&job, 0, 2, &floor, Units::Mm)),
        ..OpContext::default()
    });
    assert!(with_row.iter().any(|l| l == ROW));
}

#[test]
fn the_buttons_say_why_they_cannot_be_used() {
    let field = row(
        &corpus(),
        0,
        2,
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

/// 4d: the corner pocket added first, the clearing pocket still goes before it.
#[test]
fn pockets_added_corners_first_end_in_order() {
    let mut h = carving_alone();
    add_pocket(&mut h, CORNERS);
    Script::new(&mut h).click("Operation carve");
    add_pocket(&mut h, CLEARING);
    let after = ops(&h);
    let tools: Vec<&str> = after.iter().map(|o| o["tool"].as_str().unwrap()).collect();
    assert_eq!(tools, ["flat3", "flat1", "v90"]);
    assert_eq!(after[1]["kind"]["pocket"]["rest"], true);
}

/// 4b: an end mill too wide for the floor's narrowest place is passed over for the next
/// smaller one; with none that fits, a message says so and nothing opens.
#[test]
fn the_clearing_pocket_takes_the_largest_end_mill_that_fits() {
    let wide = |d: f64, id: &str| {
        let mut t = corpus()["tools"][1].clone();
        t["id"] = json!(id);
        t["tool"]["number"] = json!(9);
        t["tool"]["cutter"]["d"] = json!(d);
        t["tool"]["shank_d"] = json!(d);
        t
    };
    let mut h = carving_alone_with(|job| {
        job["tools"]
            .as_array_mut()
            .unwrap()
            .push(wide(20.0, "flat20"));
    });
    add_pocket(&mut h, CLEARING);
    assert_eq!(ops(&h)[0]["tool"], "flat3");

    let mut h = carving_alone_with(|job| {
        let tools = job["tools"].as_array_mut().unwrap();
        tools.truncate(1);
        tools.push(wide(20.0, "flat20"));
    });
    Script::new(&mut h).click(CLEARING);
    assert_eq!(h.state().ws.selection, Selection::Op("carve".into()));
    assert!(
        h.state()
            .messages()
            .current()
            .iter()
            .any(|m| m.code == crate::messages::code::NO_FLOOR_TOOL),
    );
}

/// The second review of #340, 2: only the pocket's own "region left uncut" rejects a tool, not
/// a note of the part's import or any other warning.
#[test]
fn only_an_uncut_region_rejects_a_tool() {
    let import = json!({ "severity": "warning", "code": "dxf_entity_skipped", "message": "x" });
    let info = json!({ "severity": "info", "code": "unreachable", "message": "y" });
    let narrow = json!({
        "severity": "warning", "code": "unreachable", "message": "region 1 is narrower"
    });
    assert_eq!(
        uncut_region(&json!({ "diagnostics": [import, info] })),
        None
    );
    assert_eq!(uncut_region(&json!({})), None);
    assert_eq!(
        uncut_region(&json!({ "diagnostics": [import, narrow] })),
        Some("region 1 is narrower")
    );
}

/// The second review of #340, 3: a button that opens nothing says why in the Messages tab,
/// whatever the reason (rule 2).
#[test]
fn a_floor_pocket_that_opens_nothing_says_why() {
    let mut h = carving_alone();
    let job = h.state().job().cloned().unwrap();
    let op = job["setups"][0]["operations"][0].clone();
    let floor = floor_of(&job, &op, Some(0.0)).unwrap();
    let errors = |h: &Harness<'_, Shell>| {
        h.state()
            .messages()
            .current()
            .iter()
            .filter(|m| m.code == crate::messages::code::NO_FLOOR_TOOL)
            .map(|m| m.text.clone())
            .collect::<Vec<_>>()
    };
    // The carving gone from where its editor found it.
    assert!(
        h.state_mut()
            .floor_pocket(&job, 0, 7, &op, &floor, false)
            .is_none()
    );
    assert!(
        errors(&h).iter().any(|t| t.contains("no longer")),
        "{:?}",
        errors(&h)
    );
    // No end mill smaller than the job's largest for the corners.
    let mut one = job.clone();
    one["tools"].as_array_mut().unwrap().truncate(2);
    assert!(
        h.state_mut()
            .floor_pocket(&one, 0, 0, &op, &floor, true)
            .is_none()
    );
    assert!(
        errors(&h).iter().any(|t| t.contains("smaller")),
        "{:?}",
        errors(&h)
    );
    // No flat end mill at all for the clearing.
    let mut none = job.clone();
    none["tools"].as_array_mut().unwrap().truncate(1);
    assert!(
        h.state_mut()
            .floor_pocket(&none, 0, 0, &op, &floor, false)
            .is_none()
    );
    assert!(
        errors(&h).iter().any(|t| t.contains("no flat end mill")),
        "{:?}",
        errors(&h)
    );
}
