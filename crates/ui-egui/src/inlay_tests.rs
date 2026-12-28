//! M5.40 through the headless harness: a flat-bottom V-carving's *Make an inlay plug…* opens
//! the inlay form, whose *Add the plug* adds the mirrored part, the plug's board and the plug in
//! one `job.edit`, one undo step; the plug's editor shows what it shares with the pocket and
//! sets only its own values. The job is corpus 32's flat-bottom drawing (placed 10 mm up), its
//! floor cleared by one pocket linked to the carving.

use crate::Selection;
use crate::Shell;
use crate::editors::inlay_form;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::inlay;
use serde_json::Value;
use serde_json::json;

const JOB: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/job.json");
const DXF: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/part.dxf");
const STL: &[u8] = include_bytes!("../../../corpus/32-vcarve-flat-drawing/part.stl");

/// Corpus 32 with one clearing pocket linked to the carving in place of its two pockets,
/// changed by `edit`, open, the carving selected.
fn carving_with(edit: impl Fn(&mut Value)) -> Harness<'static, Shell> {
    let mut job: Value = serde_json::from_slice(JOB).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.drain(0..2);
    ops.insert(
        0,
        json!({ "id": "clear", "tool": "flat3", "kind": { "pocket": { "clears": "carve" } },
                "feeds": { "rpm": 18000, "cut": 500, "plunge": 150 },
                "heights": { "step_down": 1 } }),
    );
    edit(&mut job);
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

fn carving() -> Harness<'static, Shell> {
    carving_with(|_| {})
}

fn job(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap().clone()
}

fn edits(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id.starts_with("op.") || r.id == "job.edit")
        .map(|r| r.id.clone())
        .collect()
}

/// Fills the inlay form and adds the plug.
fn add_plug(s: &mut Script<'_, '_>, glue_gap: &str, depth: &str, margin: &str) {
    s.type_into("Glue gap (mm)", glue_gap);
    s.type_into("Plug depth (mm)", depth);
    s.type_into("Margin (mm)", margin);
    s.click(inlay_form::ADD);
}

/// The carving's editor has the *Inlay* row; its button, and the context menu's entry of the
/// same name, open the inlay form, which says what the plug takes from the pocket and where
/// it lands.
#[test]
fn the_carving_opens_the_inlay_form() {
    let mut h = carving();
    let menu = h.state().menu_entries(&Selection::Op("carve".into()));
    let entry = menu.iter().find(|e| e.label == inlay::MAKE_PLUG).unwrap();
    assert_eq!(entry.disabled, None);
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    assert_eq!(s.shell().selection(), &Selection::NewInlay("carve".into()));
    s.h.get_by_label("Inspector: New inlay plug of carve");
    for label in ["Glue gap (mm)", "Plug depth (mm)", "Margin (mm)"] {
        s.h.get_by_label(label);
    }
    let said = |t: &str| {
        use crate::harness::egui_kittest::kittest::by;
        s.h.query_all(by().predicate(|n| {
            n.label().is_some_and(|l| l.contains(t)) || n.value().is_some_and(|l| l.contains(t))
        }))
        .count()
            > 0
    };
    assert!(said("From the pocket: the V-bit v90, its floor depth 2"));
    s.type_into("Glue gap (mm)", "0.5");
    let said = |t: &str| {
        use crate::harness::egui_kittest::kittest::by;
        s.h.query_all(by().predicate(|n| {
            n.label().is_some_and(|l| l.contains(t)) || n.value().is_some_and(|l| l.contains(t))
        }))
        .count()
            > 0
    };
    assert!(said("less the glue gap 0.5"), "the start depth");
    assert!(said("= 1.5"), "the start depth");
    assert!(said("nesting and its finished part"));
    assert!(said("mirrored about the stock's middle across x"));
    assert!(said("does not move it"));
    assert!(edits(s.h).is_empty(), "opening runs nothing");
}

/// *Add the plug* adds the mirrored part (the drawing's placement 10 mm up, then mirrored about
/// x = 35), the plug's board with the clearing pocket's copy and the plug, in one `job.edit`;
/// the plug is selected; one undo takes all of it back.
#[test]
fn adding_the_plug_is_one_edit_and_one_undo() {
    let mut h = carving();
    let before = job(&h);
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "5");
    assert_eq!(edits(s.h), ["job.edit"]);
    assert_eq!(s.shell().selection(), &Selection::Op("carve-plug".into()));
    let after = job(s.h);
    let part = &after["parts"][2];
    assert_eq!(part["id"], "drawing-mirrored");
    assert_eq!(
        part["transform"],
        json!([
            [-1.0, 0.0, 0.0, 70.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 10.0]
        ])
    );
    let setup = &after["setups"][1];
    assert_eq!(setup["id"], "top-plug");
    assert!(setup.get("verify_part").is_none());
    let ops = setup["operations"].as_array().unwrap();
    assert_eq!(ops[0]["kind"]["pocket"]["clears"], "carve-plug");
    assert_eq!(
        ops[1]["kind"]["vcarve"]["inlay"],
        json!({ "of": "carve", "glue_gap": 0.5, "depth": 4.0, "margin": 5.0 })
    );
    assert!(
        s.h.state_mut()
            .call("job.validate", json!({ "session": true }))
            .is_ok()
    );
    s.h.state_mut().call("job.undo", json!({})).unwrap();
    s.h.state_mut().refresh();
    assert_eq!(job(s.h), before);
}

/// A value left out or out of range sends nothing and is marked at its field.
#[test]
fn a_wrong_value_is_marked_at_its_field() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "-1");
    assert!(edits(s.h).is_empty(), "{:?}", edits(s.h));
    let form = s.shell().ws.forms.get(inlay_form::KEY).cloned().unwrap();
    assert!(form.errors.contains_key("/margin"), "{:?}", form.errors);
    assert_eq!(s.shell().selection(), &Selection::NewInlay("carve".into()));
}

/// The plug's editor shows what it takes from the pocket, read there, and its own values; no
/// V-carving field it may not set. *Show the pocket* selects the pocket, and the pocket offers
/// no second plug.
#[test]
fn the_plugs_editor_shows_what_it_shares() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "5");
    s.h.get_by_label(inlay::SHOW_POCKET);
    {
        use crate::harness::egui_kittest::kittest::by;
        let shows = |t: &str| {
            s.h.query_all(by().predicate(|n| {
                n.label().is_some_and(|l| l.contains(t)) || n.value().is_some_and(|l| l.contains(t))
            }))
            .count()
                > 0
        };
        assert!(shows("The V-bit v90, the start depth 1.5"));
        assert!(shows("floor depth 2"));
    }
    for label in ["Glue gap (mm)", "Plug depth (mm)", "Margin (mm)"] {
        s.h.get_by_label(label);
    }
    for absent in [
        "Flat bottom",
        "Start depth (mm)",
        "Bottom (mm)",
        inlay::POCKET_ROW,
    ] {
        assert!(s.h.query_by_label(absent).is_none(), "{absent}");
    }
    s.click(inlay::SHOW_POCKET);
    assert_eq!(s.shell().selection(), &Selection::Op("carve".into()));
    let menu = s.h.state().menu_entries(&Selection::Op("carve".into()));
    let entry = menu.iter().find(|e| e.label == inlay::MAKE_PLUG).unwrap();
    assert!(
        entry
            .disabled
            .as_deref()
            .is_some_and(|w| w.contains("has a plug already")),
        "{entry:?}"
    );
}

/// A carving that cannot be a pocket says why at its button.
#[test]
fn the_button_says_why_it_cannot_be_used() {
    let h = carving_with(|j| {
        j["setups"][0]["operations"][1]["kind"]["vcarve"]["start_depth"] = json!(1);
    });
    let menu = h.state().menu_entries(&Selection::Op("carve".into()));
    let entry = menu.iter().find(|e| e.label == inlay::MAKE_PLUG).unwrap();
    assert!(
        entry
            .disabled
            .as_deref()
            .is_some_and(|w| w.contains("start depth")),
        "{entry:?}"
    );
}

/// The plug the action adds plans: the engine resolves the link and generates the plug's board.
#[test]
fn the_plug_plans() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "12");
    let v = s.h.state_mut().call(
        "toolpath.generate",
        json!({ "session": true, "setup": "top-plug" }),
    );
    assert!(v.is_ok(), "{v:?}");
}

/// A glue gap at or past the pocket's floor depth (2 mm here), or a plug floor past the V-bit's
/// reach (its cone, 6.35 mm), is the engine's own bound: marked at its field before anything
/// is sent.
#[test]
fn the_form_checks_the_engines_bounds() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "5", "8", "12");
    assert!(edits(s.h).is_empty(), "{:?}", edits(s.h));
    let form = s.shell().ws.forms.get(inlay_form::KEY).cloned().unwrap();
    assert!(
        form.errors
            .get("/glue_gap")
            .is_some_and(|e| e.contains("floor depth 2")),
        "{:?}",
        form.errors
    );
    add_plug(&mut s, "0.5", "7", "12");
    assert!(edits(s.h).is_empty(), "{:?}", edits(s.h));
    let form = s.shell().ws.forms.get(inlay_form::KEY).cloned().unwrap();
    assert!(
        form.errors
            .get("/depth")
            .is_some_and(|e| e.contains("cutting depth 6.35")),
        "{:?}",
        form.errors
    );
    assert!(!form.errors.contains_key("/glue_gap"), "{:?}", form.errors);
}

/// A new V-bit on the pocket is its plug's too: one `job.edit`, one undo step.
#[test]
fn the_pockets_new_bit_is_its_plugs() {
    let mut h = carving_with(|j| {
        let mut v60 = j["tools"][0].clone();
        v60["id"] = json!("v60");
        v60["tool"]["number"] = json!(4);
        v60["tool"]["name"] = json!("60 degree V-bit");
        v60["tool"]["cutter"]["angle"] = json!(60);
        j["tools"].as_array_mut().unwrap().push(v60);
    });
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "12");
    let added = job(s.h);
    s.click(inlay::SHOW_POCKET);
    s.choose("Tool", "v60");
    s.click("Apply operation");
    assert_eq!(edits(s.h), ["job.edit", "job.edit"]);
    let after = job(s.h);
    assert_eq!(after["setups"][0]["operations"][1]["tool"], "v60");
    assert_eq!(after["setups"][1]["operations"][1]["tool"], "v60");
    assert!(
        s.h.state_mut()
            .call("job.validate", json!({ "session": true }))
            .is_ok()
    );
    s.h.state_mut().call("job.undo", json!({})).unwrap();
    s.h.state_mut().refresh();
    assert_eq!(job(s.h), added);
}

/// With a margin of 5 the clearing pocket's 3 mm end mill fits nowhere on the plug's board:
/// the engine says so (`nothing_to_cut`), it does not drop the pocket silently.
#[test]
fn a_margin_too_narrow_for_the_clearing_pocket_is_said() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "5");
    let v = s.h.state_mut().call(
        "toolpath.generate",
        json!({ "session": true, "setup": "top-plug" }),
    );
    let e = v.unwrap_err();
    assert_eq!(e.code, "nothing_to_cut", "{e:?}");
    // At the clearing pocket's copy, the plug board's first operation.
    let text = format!("{:?}", e.location);
    assert!(text.contains("/setups/1/operations/0/"), "{text}");
}

/// The form of a carving that cannot be a pocket (here a start depth; likewise a floor depth
/// the job does not give, `inlay::can_be_pocket`) says why and has no *Add the plug*: nothing
/// can be sent.
#[test]
fn the_form_of_a_refused_pocket_says_why_and_cannot_send() {
    let mut h = carving_with(|j| {
        j["setups"][0]["operations"][1]["kind"]["vcarve"]["start_depth"] = json!(1);
    });
    h.state_mut().select(Selection::NewInlay("carve".into()));
    h.run();
    use crate::harness::egui_kittest::kittest::by;
    let said = h
        .query_all(by().predicate(|n| {
            n.label()
                .is_some_and(|l| l.contains("Remove the start depth"))
                || n.value()
                    .is_some_and(|l| l.contains("Remove the start depth"))
        }))
        .count();
    assert!(said > 0);
    assert!(h.query_by_label(inlay_form::ADD).is_none());
    assert!(h.query_by_label("Glue gap (mm)").is_none());
    assert!(edits(&h).is_empty());
}

/// M2n.5: a carving renamed in its editor takes the pocket clearing its floor and its plug
/// along, in one edit and one undo step; the job stays valid and the carving stays selected.
#[test]
fn renaming_the_carving_renames_its_links() {
    let mut h = carving();
    let mut s = Script::new(&mut h);
    s.click(inlay::MAKE_PLUG);
    add_plug(&mut s, "0.5", "4", "5");
    s.click("Operation carve");
    let before = job(s.h);
    let sent = edits(s.h).len();
    s.type_into("Operation name", "walls");
    s.click("Apply operation");
    let after = job(s.h);
    assert_eq!(after["setups"][0]["operations"][1]["id"], "walls");
    assert_eq!(
        after["setups"][0]["operations"][0]["kind"]["pocket"]["clears"],
        "walls"
    );
    assert_eq!(
        after["setups"][1]["operations"][1]["kind"]["vcarve"]["inlay"]["of"],
        "walls"
    );
    assert_eq!(edits(s.h)[sent..], ["job.edit"]);
    assert_eq!(s.shell().selection(), &Selection::Op("walls".into()));
    assert!(
        s.h.state_mut()
            .call("job.validate", json!({ "session": true }))
            .is_ok()
    );
    s.h.state_mut().call("job.undo", json!({})).unwrap();
    s.h.state_mut().refresh();
    assert_eq!(job(s.h), before);
}
