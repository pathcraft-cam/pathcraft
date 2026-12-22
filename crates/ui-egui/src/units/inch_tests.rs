//! M2c.5, inch display: with the preference on inches, every length is shown and typed in
//! inches (labels, values, defaults, the status bar, the job tree), feeds in in/min, while the
//! job and the commands stay in mm: a typed value is sent × 25.4 exactly, and a value shown
//! rounded and left alone is no change and is never sent.

use super::*;
use crate::Selection;
use crate::Shell;
use crate::form::Form;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use serde_json::Value;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

fn files() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host
}

fn shell() -> Harness<'static, Shell> {
    harness_sized(shell_with(files()), TALL)
}

/// The shell with the corpus 07 pocket job built through the editors, in mm.
fn pocket_job() -> Harness<'static, Shell> {
    let mut h = shell();
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

/// Applies `units` in the Preferences dialog (Job tab), as a user does.
fn set_units(h: &mut Harness<'_, Shell>, units: Units) {
    let mut s = Script::new(h);
    s.click("Job");
    s.click(crate::prefs::PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::Units,
    ));
    s.choose(crate::prefs::UNITS, units.text());
    s.click(crate::prefs::APPLY);
    assert_eq!(h.state().units(), units, "{:?}", h.state().problem_lines());
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn value(h: &Harness<'_, Shell>, label: &str) -> Option<String> {
    h.get_by_label(label).value()
}

/// The commands that change the job, with their params, from log entry `from` on.
fn edits(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, Value)> {
    let ids = ["job.edit", "op.update", "op.add", "job.rename"];
    h.state().log()[from..]
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

/// The fields marked as changed (M2d.5: their description starts "Changed").
fn changed(h: &Harness<'_, Shell>) -> Vec<String> {
    use crate::harness::egui_kittest::kittest::by;
    h.query_all(by().predicate(|n| {
        n.description()
            .is_some_and(|d| d.starts_with(crate::form::CHANGED))
    }))
    .map(|n| n.accesskit_node().label().unwrap_or_default())
    .collect()
}

/// Every accessibility label shown, for the unit checks.
fn labels(h: &Harness<'_, Shell>) -> Vec<String> {
    use crate::harness::egui_kittest::kittest::by;
    h.query_all(by().predicate(|_| true))
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

/// In inches, the operation editor's lengths and feeds say "(in)" and "(in/min)", the speed
/// and angles keep theirs, and no label is left in mm; the values are the job's in inches,
/// rounded to four decimals.
#[test]
fn labels_and_values_are_in_inches() {
    let mut h = pocket_job();
    set_units(&mut h, Units::Inch);
    click(&mut h, "Operation pocket");
    for (label, shown) in [
        ("Bottom (in)", "-0.1575"),
        ("Step down (in)", "0.0787"),
        ("Cut feed (in/min)", "39.3701"),
        ("Plunge feed (in/min)", "11.811"),
        ("Helix radius (in)", "0.0787"),
        ("Spindle (rpm)", "18000"),
        ("Helix angle (deg)", "3"),
    ] {
        assert_eq!(value(&h, label).as_deref(), Some(shown), "{label}");
    }
    let mm: Vec<String> = labels(&h)
        .into_iter()
        .filter(|l| l.contains("(mm)") || l.contains("(mm/min)"))
        .collect();
    assert!(mm.is_empty(), "{mm:?}");
    // The other editors too: the part's move, the tool's sizes, the stock's sizes.
    click(&mut h, "Part plate");
    assert_eq!(value(&h, "Position (in) x").as_deref(), Some("0.3937"));
    click(&mut h, "Tool flat6");
    assert_eq!(value(&h, "Cutter diameter (in)").as_deref(), Some("0.2362"));
    click(&mut h, "Properties of top");
    assert_eq!(value(&h, "Stock size (in) x").as_deref(), Some("3.1496"));
    h.get_by_label_contains("Placed against the part's box, 2.3622 × 1.5748 × 0 in");
    let mm: Vec<String> = labels(&h)
        .into_iter()
        .filter(|l| l.contains("(mm)") || l.contains("(mm/min)"))
        .collect();
    assert!(mm.is_empty(), "{mm:?}");
    // Back in mm, everything is as it was.
    set_units(&mut h, Units::Mm);
    click(&mut h, "Operation pocket");
    assert_eq!(value(&h, "Cut feed (mm/min)").as_deref(), Some("1000"));
    assert_eq!(value(&h, "Bottom (mm)").as_deref(), Some("-4"));
}

/// A value typed in inches is sent in mm, × 25.4 exactly and unrounded; the fields left alone
/// are not sent, though they show rounded values.
#[test]
fn typing_inches_sends_exact_mm() {
    let mut h = pocket_job();
    set_units(&mut h, Units::Inch);
    click(&mut h, "Operation pocket");
    let from = h.state().log().len();
    type_into(&mut h, "Step down (in)", "0.0625");
    type_into(&mut h, "Cut feed (in/min)", "40");
    // An inch value with no short mm equivalent: sent as × 25.4 gives it.
    type_into(&mut h, "Plunge feed (in/min)", "11.8");
    click(&mut h, "Apply operation");
    let sent = edits(&h, from);
    assert_eq!(sent.len(), 1, "{sent:?} {:?}", h.state().problem_lines());
    assert_eq!(sent[0].0, "op.update");
    assert_eq!(
        sent[0].1["changes"],
        json!({
            "heights": { "step_down": 1.5875 },
            "feeds": { "cut": 1016.0, "plunge": 11.8 * MM_PER_INCH },
        })
    );
    let op = &h.state().job().unwrap()["setups"][0]["operations"][0];
    assert_eq!(op["heights"]["step_down"], json!(1.5875));
    assert_eq!(op["feeds"]["plunge"].as_f64(), Some(11.8 * 25.4));
    // The bottom, shown as -0.1575 in, is still -4 mm exactly.
    assert_eq!(op["heights"]["bottom"], json!(-4.0));
}

/// A form shown in inches untouched holds no change and marks nothing, in every editor: the
/// rounded texts stand for the job's exact values, so it has no Apply to send them. One field
/// changed sends that field alone; its neighbours keep
/// their exact values.
#[test]
fn an_untouched_field_sends_nothing_and_is_not_marked() {
    let mut h = pocket_job();
    set_units(&mut h, Units::Inch);
    let before = h.state().job().unwrap().clone();
    for (node, apply) in [
        ("Operation pocket", "Apply operation"),
        ("Part plate", "Apply part"),
        ("Tool flat6", "Apply tool"),
        ("Properties of top", crate::editors::APPLY_PROPERTIES),
    ] {
        click(&mut h, node);
        assert_eq!(changed(&h), Vec::<String>::new(), "{node}");
        assert!(h.query_by_label(apply).is_none(), "{node}");
    }
    assert_eq!(h.state().job().unwrap(), &before);
    // One stock size changed: the other axes keep their numbers exactly.
    click(&mut h, "Properties of top");
    type_into(&mut h, "Stock size (in) y", "2.5");
    assert_eq!(changed(&h), ["Stock size (in) y"]);
    let from = h.state().log().len();
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(edits(&h, from).len(), 1, "{:?}", h.state().problem_lines());
    let shape = &h.state().job().unwrap()["setups"][0]["stock"]["shape"]["box"];
    // Centred on the drawing (Y 10 to 50): 63.5 mm around 30.
    assert_eq!(shape["min"], json!([0.0, 30.0 - 31.75, 0.0]));
    assert_eq!(shape["max"], json!([80.0, 30.0 + 31.75, 15.0]));
    // Typed back as shown, a field is unchanged.
    click(&mut h, "Operation pocket");
    type_into(&mut h, "Cut feed (in/min)", "40");
    type_into(&mut h, "Cut feed (in/min)", "39.3701");
    assert_eq!(changed(&h), Vec::<String>::new());
}

/// The status bar's units and boxes, the job tree's values and the new operation's defaults
/// are in inches; the second unit of a stepover is a length in inches.
#[test]
fn the_status_bar_and_the_tree_show_inches() {
    let mut h = pocket_job();
    set_units(&mut h, Units::Inch);
    let items = h.state().status_items();
    assert_eq!(items[0], "Units: in");
    assert_eq!(
        items[2],
        "Stock: 3.1496 × 2.3622 × 0.5906 in (X 0…3.1496, Y 0…2.3622, Z -0.5906…0)"
    );
    h.get_by_label("Units: in");
    // The job tree: the stock's size (its properties folded) and the operation's bottom.
    let values: Vec<String> = h.state().tree_rows().into_iter().map(|r| r.value).collect();
    for v in [
        "Aluminium · box 3.1496 × 2.3622 × 0.5906 in",
        "to -0.1575 in · T1",
    ] {
        assert!(values.iter().any(|x| x == v), "{v}: {values:?}");
    }
    // A new pocket: its defaults in inches, the stepover's second unit a length in inches.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    assert_eq!(
        h.state().ws.selection,
        Selection::NewOp("pocket".to_owned())
    );
    type_into(&mut h, "Stepover (× Ø)", "0.5");
    h.get_by_label_contains("0.5 × Ø = 0.1181 in");
    // The defaults an empty field stands for, in inches.
    let ctx = crate::editors::OpContext {
        tool_d: Some(6.0),
        stock_top: Some(0.0),
        units: Units::Inch,
        ..Default::default()
    };
    let mut defaults = Vec::new();
    crate::form::walk(
        &crate::editors::op_fields("pocket", &ctx),
        false,
        &mut |f, _| {
            if let Some(p) = &f.placeholder {
                defaults.push((f.label.clone(), p.clone()));
            }
        },
    );
    for (label, default) in [
        ("Step down (mm)", "¼ × tool Ø = 0.0591"),
        ("Top (mm)", "stock top = 0"),
    ] {
        assert!(
            defaults.contains(&(label.to_owned(), default.to_owned())),
            "{label}: {defaults:?}"
        );
    }
}

/// The display units do not change while an editor has edits not applied: they are shown in
/// the units the editor loaded, and Apply preferences says why it waits.
#[test]
fn units_wait_for_unapplied_edits() {
    let mut h = pocket_job();
    click(&mut h, "Operation pocket");
    type_into(&mut h, "Step down (mm)", "1.5");
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click(crate::prefs::PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::Units,
    ));
    s.choose(crate::prefs::UNITS, "Inches");
    assert!(
        h.get_by_label(crate::prefs::APPLY)
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_label_contains("An editor has edits not applied");
    click(&mut h, crate::prefs::CANCEL);
    assert_eq!(h.state().units(), Units::Mm);
    click(&mut h, "Operation pocket");
    assert_eq!(value(&h, "Step down (mm)").as_deref(), Some("1.5"));
}

/// The values of the pocket job in mm and in inches, each exact in the other (an inch is
/// 25.4 mm): (label in mm, its axis or "", mm, inches).
const POCKET_VALUES: [(&str, &str, &str, &str); 17] = [
    ("Cutter diameter (mm)", "", "6.35", "0.25"),
    ("Flute length (mm)", "", "25.4", "1"),
    ("Shank diameter (mm)", "", "6.35", "0.25"),
    ("Stickout (mm)", "", "31.75", "1.25"),
    ("Gauge length (mm)", "", "50.8", "2"),
    ("Position (mm)", "x", "12.7", "0.5"),
    ("Position (mm)", "y", "12.7", "0.5"),
    ("Position (mm)", "z", "12.7", "0.5"),
    ("Stock size (mm)", "x", "101.6", "4"),
    ("Stock size (mm)", "y", "50.8", "2"),
    ("Stock size (mm)", "z", "12.7", "0.5"),
    ("Cut feed (mm/min)", "", "812.8", "32"),
    ("Plunge feed (mm/min)", "", "203.2", "8"),
    ("Bottom (mm)", "", "-3.175", "-0.125"),
    ("Step down (mm)", "", "1.5875", "0.0625"),
    ("Helix radius (mm)", "", "1.5875", "0.0625"),
    ("Helix angle (deg)", "", "3", "3"),
];

/// Types the value of `label` (and `axis`) of [`POCKET_VALUES`] in `units`.
fn type_value(s: &mut Script<'_, '_>, units: Units, label: &str) {
    for (l, axis, mm, inch) in POCKET_VALUES {
        if format!("{l} {axis}").trim() != label {
            continue;
        }
        let shown = units.label(l);
        let field = format!("{shown} {axis}");
        let text = match units {
            Units::Mm => mm,
            Units::Inch => inch,
        };
        s.type_into(field.trim(), text);
        return;
    }
    panic!("no value for {label}");
}

/// The pocket job built through the editors as [`crate::harness::build_pocket_job`] builds
/// it, its lengths typed in `units`.
fn build_pocket(h: &mut Harness<'_, Shell>, units: Units) -> Value {
    set_units(h, units);
    let mut s = Script::new(h);
    s.click("New job");
    s.type_into("Job name", "07-pocket-rect");
    s.click(crate::editors::APPLY_JOB);
    s.click("Add tool");
    s.type_into("Tool name", "flat6");
    s.type_into("Tool description", "flat end mill");
    for l in [
        "Cutter diameter (mm)",
        "Flute length (mm)",
        "Shank diameter (mm)",
        "Stickout (mm)",
        "Gauge length (mm)",
    ] {
        type_value(&mut s, units, l);
    }
    s.type_into("Flutes", "2");
    s.click("Centre cutting");
    s.click("Add the tool");
    s.click("Geometry");
    s.pick_file("Import part…", PART_PATH);
    for l in ["Position (mm) x", "Position (mm) y", "Position (mm) z"] {
        type_value(&mut s, units, l);
    }
    s.click("Apply part");
    s.click("Job");
    s.click("Add setup");
    for l in [
        "Stock size (mm) x",
        "Stock size (mm) y",
        "Stock size (mm) z",
    ] {
        type_value(&mut s, units, l);
    }
    s.choose("Material", "Aluminium");
    s.click("Origin: top front left corner");
    s.click(crate::editors::ADD_PROPERTIES);
    s.click("Toolpaths");
    s.click("Add pocket");
    s.type_into("Operation name", "pocket");
    s.type_into("Spindle (rpm)", "18000");
    for l in [
        "Cut feed (mm/min)",
        "Plunge feed (mm/min)",
        "Bottom (mm)",
        "Step down (mm)",
    ] {
        type_value(&mut s, units, l);
    }
    s.choose("Entry", "Helix");
    type_value(&mut s, units, "Helix radius (mm)");
    type_value(&mut s, units, "Helix angle (deg)");
    s.click("Add the operation");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(h.state().ws.selection, Selection::Op("pocket".into()));
    h.state().job().unwrap().clone()
}

/// The pocket job built through the UI in inches, with values typed that are exactly those
/// typed in mm (0.25 in = 6.35 mm), is the job built in mm, number for number.
#[test]
fn the_pocket_job_built_in_inches_is_the_one_built_in_mm() {
    let mm = build_pocket(&mut shell(), Units::Mm);
    let inch = build_pocket(&mut shell(), Units::Inch);
    assert_eq!(inch, mm);
    let op = &mm["setups"][0]["operations"][0];
    assert_eq!(op["feeds"]["cut"], json!(812.8));
    assert_eq!(mm["tools"][0]["tool"]["cutter"]["d"], json!(6.35));
}

/// A form in inches keeps each value it showed rounded: the value itself is written while its
/// text stands; a typed text is × 25.4; the editor's own values (a preset's) are shown in
/// inches and written as given; a list item's exact values follow it when an item before it
/// is removed. In mm the form is as it always was.
#[test]
fn a_form_in_inches_keeps_the_exact_values() {
    let fields = vec![
        crate::form::Field::num("Step down (mm)", "/a"),
        crate::form::Field::num("Cut feed (mm/min)", "/b"),
        crate::form::Field::num("Spindle (rpm)", "/c"),
        crate::form::Field::new(
            "Presets",
            "/p",
            crate::form::Kind::List {
                item: "preset".into(),
                fields: vec![crate::form::Field::req("Preset step down (mm)", "/d")],
            },
        ),
    ];
    let source = json!({ "a": 6, "b": 1000.0, "c": 18000.0, "p": [{ "d": 1.0 }, { "d": 2.0 }] });
    let mut f = Form::load_in(&fields, &source, Units::Inch);
    assert_eq!(f.values["/a"], "0.2362");
    assert_eq!(f.values["/b"], "39.3701");
    assert_eq!(f.values["/c"], "18000");
    assert_eq!(f.values["/p/1/d"], "0.0787");
    assert!(!f.changed());
    assert_eq!(f.build(&fields), Some(source.clone()));
    assert_eq!(f.mm_values()["/a"], "6");
    // A typed value, × 25.4.
    f.values.insert("/a".into(), "0.25".into());
    assert_eq!(f.build(&fields).unwrap()["a"], json!(6.35));
    assert_eq!(f.mm_values()["/a"], "6.35");
    assert!(f.differs("/a"));
    // A value the editor gives, in mm (a preset's step down): shown in inches, written as
    // given, no change.
    f.set_loaded_mm("/a", "1.5");
    assert_eq!(f.values["/a"], "0.0591");
    assert_eq!(f.build(&fields).unwrap()["a"], json!(1.5));
    assert!(!f.differs("/a"));
    assert_eq!(f.shown_of("/b", "812.8").as_deref(), Some("32"));
    assert_eq!(f.shown_of("/c", "300").as_deref(), Some("300"));
    // The first preset removed: the second keeps its exact 2 mm (0.0787 in).
    f.remove_item("/p", 0);
    assert_eq!(f.build(&fields).unwrap()["p"], json!([{ "d": 2.0 }]));
    // A number too large for mm is an error, never an infinity sent.
    f.values.insert("/b".into(), "1e308".into());
    assert_eq!(f.build(&fields), None);
    // The same form in mm: the texts are the values' own.
    let g = Form::load_in(&fields, &source, Units::Mm);
    assert_eq!(g.values["/a"], "6");
    assert!(g.scaled.is_empty() && g.exact.is_empty());
    assert_eq!(g.values, Form::load(&fields, &source).values);
}

/// A form loaded in mm never reads a field labelled in inches as mm: such a field (which the
/// shell never draws: a form shows the units it loaded) is an error, and nothing is built.
#[test]
fn a_form_never_reads_inches_as_mm() {
    let fields = vec![crate::form::Field::num("Step down (in)", "/a")];
    let mut f = Form::load(&fields, &json!({ "a": 6 }));
    assert!(f.build(&fields).is_none());
    assert!(f.errors["/a"].contains("other units"), "{:?}", f.errors);
}
