//! M2d.9: an operation's feeds against its tool's library preset for the stock material. The
//! comparison as a function (the form's reading and rounding, the material, a tool not in the
//! library, the preset Save writes); in the editor: no button where the values match, *Load
//! from library* filling the fields as a pending change that one `op.update` applies, *Save to
//! library* only after its prompt, changing the library and not the job, only *Save as preset
//! for <material>* without a preset, nothing for a tool not in the library, and the stock's
//! material choosing the preset compared.

use super::*;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::tool_library::LIBRARY_NAME;
use crate::tool_library::TOOLS_SCHEMA;

const POCKET_DXF: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");
const FORM: &str = "op:pocket";

/// A feed preset for `material`.
fn preset(material: Value, rpm: f64, cut: f64, plunge: f64, step_down: f64, over: f64) -> Value {
    json!({
        "material": material, "rpm": rpm, "cut": cut, "plunge": plunge,
        "step_down": step_down, "step_over": over
    })
}

/// The library's aluminium preset of the tests: the pocket's spindle speed, cut feed and step
/// down differ from it; its stepover is the pocket's 0.4 of the 6 mm tool, its step down has
/// more decimals than the form shows.
fn aluminium() -> Value {
    preset(json!("aluminium"), 12000.0, 1500.0, 300.0, 1.5875, 2.4)
}

/// A library tool with the job's tool's id and values (the corpus pocket's flat6) and
/// `presets`.
fn flat6(presets: Vec<Value>) -> Value {
    json!({
        "id": "flat6",
        "tool": {
            "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6.0 },
            "flute_length": 20.0, "shank_d": 6.0, "stickout": 30.0, "gauge_length": 70.0,
            "flutes": 2, "center_cutting": true
        },
        "presets": presets
    })
}

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
}

impl Fixture {
    /// The corpus pocket job (aluminium stock, the pocket with tool flat6) open over a
    /// settings store holding `tools` as the library, its pocket's editor shown.
    fn new(tools: &[Value]) -> Fixture {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
        let settings = MemSettings::over(&files);
        let text = json!({ "schema": TOOLS_SCHEMA, "tools": tools }).to_string();
        settings
            .store
            .borrow_mut()
            .insert(LIBRARY_NAME.into(), text.into_bytes());
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        let r = h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        h.state_mut().refresh();
        h.run();
        let mut f = Fixture { h, settings };
        f.click("Operation pocket");
        f
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    fn type_into(&mut self, label: &str, text: &str) {
        Script::new(&mut self.h).type_into(label, text);
    }

    fn shown(&self, label: &str) -> bool {
        self.h.query_by_label(label).is_some()
    }

    fn job(&self) -> Value {
        self.h.state().job().cloned().unwrap_or_default()
    }

    fn pocket(&self) -> Value {
        self.job()["setups"][0]["operations"][0].clone()
    }

    fn value(&self, key: &str) -> String {
        self.h.state().ws.forms[FORM].values[key].clone()
    }

    fn ran(&self) -> Vec<String> {
        self.h
            .state()
            .log()
            .iter()
            .map(|r| r.id.clone())
            // Leaving a field checks it, changing nothing.
            .filter(|id| !["job.get", "view.scene", "job.validate"].contains(&id.as_str()))
            .collect()
    }

    fn stored(&self) -> Value {
        let b = self.settings.store.borrow().get(LIBRARY_NAME).cloned();
        serde_json::from_slice(&b.unwrap()).unwrap()
    }

    /// The labels of the fields marked as changed (M2d.5: their description is the note).
    fn changed(&self) -> Vec<String> {
        use crate::harness::egui_kittest::kittest::by;
        let mut v: Vec<String> = self
            .h
            .query_all(by().predicate(|n| {
                n.description()
                    .is_some_and(|d| d.starts_with(crate::form::CHANGED))
            }))
            .filter_map(|n| n.accesskit_node().label())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The setup's stock material set to `material`, as its editor would apply it.
    fn material(&mut self, material: Value) {
        self.h
            .state_mut()
            .call(
                "job.edit",
                json!({ "patch": [{ "op": "replace", "path": "/setups/0/stock/material",
                                    "value": material }] }),
            )
            .unwrap();
        self.h.state_mut().refresh();
        self.h.run();
    }
}

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn job_with(material: Value) -> Value {
    let mut job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    job["setups"][0]["stock"]["material"] = material;
    job
}

/// The form's reading: a number in another spelling, or past the three decimals the form
/// shows, is the same value; an empty field or a word is not a number.
#[test]
fn values_compare_as_the_form_reads_them() {
    assert!(same("1.5875", &mm(1.5875)));
    assert!(same(" 18000 ", "18000.0"));
    assert!(same("0.40", "0.4"));
    assert!(same("1e3", "1000"));
    assert!(!same("1.59", "1.588"));
    assert!(!same("", "2"));
    assert!(!same("abc", "2"));
    assert!(same("", " "));
}

/// The comparison as a function: the keys the kind takes from a preset, the stepover as a
/// fraction of the job tool's diameter, the stock's material choosing the preset, a tool not in
/// the library and a stock without a material giving nothing, and the preset Save writes.
#[test]
fn the_feeds_compare_with_the_preset_for_the_material() {
    let wood = json!({ "wood": { "kind": "oak" } });
    let lib = vec![flat6(vec![
        aluminium(),
        preset(wood.clone(), 9000.0, 2000.0, 500.0, 3.0, 3.0),
    ])];
    let step_down = mm(1.5875);
    let form = values(&[
        ("/tool", "flat6"),
        ("/feeds/rpm", "12000"),
        ("/feeds/cut", "1500"),
        ("/feeds/plunge", "300"),
        ("/heights/step_down", &step_down),
        ("/kind/pocket/stepover", "0.4"),
    ]);
    let shown: f64 = step_down.parse().unwrap();
    let al = library_feeds(&job_with(json!("aluminium")), &lib, 0, "pocket", &form).unwrap();
    assert_eq!(al.tool, "flat6");
    assert!(al.matches(), "{al:?}");
    // Save keeps the library's exact numbers where the fields agree with them.
    assert_eq!(al.save, Ok(aluminium()));

    // Another material: its preset is compared.
    let oak = library_feeds(&job_with(wood.clone()), &lib, 0, "pocket", &form).unwrap();
    assert!(!oak.matches());
    assert_eq!(
        oak.differing,
        [
            "Spindle (rpm)",
            "Cut feed (mm/min)",
            "Plunge feed (mm/min)",
            "Step down (mm)",
            "Stepover (× Ø)"
        ]
    );
    assert_eq!(
        oak.save,
        Ok(preset(wood.clone(), 12000.0, 1500.0, 300.0, shown, 2.4))
    );
    // A material the tool has no preset for.
    let pcb = library_feeds(&job_with(json!("pcb")), &lib, 0, "pocket", &form).unwrap();
    assert_eq!(pcb.preset, None);
    assert!(!pcb.matches() && pcb.differing.is_empty());
    assert_eq!(
        pcb.save,
        Ok(preset(json!("pcb"), 12000.0, 1500.0, 300.0, shown, 2.4))
    );

    // A profile takes no stepover from a preset: Save keeps the library preset's, and with
    // none for the material (nor the job tool's), says why it cannot save.
    let profile = library_feeds(&job_with(json!("aluminium")), &lib, 0, "profile", &form);
    let profile = profile.unwrap();
    assert!(profile.matches());
    assert_eq!(profile.save.as_ref().unwrap()["step_over"], 2.4);
    let none = library_feeds(&job_with(json!("pcb")), &lib, 0, "profile", &form).unwrap();
    assert!(none.save.unwrap_err().contains("stepover"));
    // An empty feed or one that is no number cannot be saved.
    let mut empty = form.clone();
    empty.insert("/feeds/cut".into(), String::new());
    let r = library_feeds(&job_with(json!("aluminium")), &lib, 0, "pocket", &empty).unwrap();
    assert_eq!(r.save, Err("Type the cut feed first".to_owned()));
    assert_eq!(r.differing, ["Cut feed (mm/min)"]);
    empty.insert("/feeds/cut".into(), "fast".into());
    let r = library_feeds(&job_with(json!("aluminium")), &lib, 0, "pocket", &empty).unwrap();
    assert!(r.save.unwrap_err().contains("no number"));

    // Nothing for a tool not in the library, or a stock without a material.
    let other = vec![json!({ "id": "other", "tool": {}, "presets": [aluminium()] })];
    assert_eq!(
        library_feeds(&job_with(json!("aluminium")), &other, 0, "pocket", &form),
        None
    );
    assert_eq!(
        library_feeds(&job_with(Value::Null), &lib, 0, "pocket", &form),
        None
    );
}

/// Different values: both buttons. *Load from library* fills the fields, marked as changed and
/// not applied; the buttons go, a note says they match; *Apply operation* sends them as one
/// `op.update`, which Undo takes back.
#[test]
fn load_from_library_is_a_pending_change_applied_once() {
    let mut f = Fixture::new(&[flat6(vec![aluminium()])]);
    assert!(f.shown(LOAD) && f.shown(SAVE));
    f.h.get_by_label_contains(
        "Not your library tool flat6's preset for aluminium: Spindle (rpm), Cut feed \
         (mm/min), Step down (mm)",
    );
    let before = f.pocket();
    let n = f.ran().len();
    f.click(LOAD);
    assert_eq!(f.ran().len(), n, "Load runs nothing");
    assert_eq!(f.pocket(), before);
    assert_eq!(f.value("/feeds/rpm"), "12000");
    assert_eq!(f.value("/feeds/cut"), "1500");
    assert_eq!(f.value("/feeds/plunge"), "300");
    assert_eq!(f.value("/heights/step_down"), mm(1.5875));
    assert_eq!(f.value("/kind/pocket/stepover"), "0.4");
    assert_eq!(
        f.changed(),
        ["Cut feed (mm/min)", "Spindle (rpm)", "Step down (mm)"]
    );
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
    f.h.get_by_label("The same as your library tool flat6's preset for aluminium");

    f.click("Apply operation");
    assert_eq!(f.ran()[n..], ["op.update"]);
    let op = f.pocket();
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 12000.0, "cut": 1500.0, "plunge": 300.0 })
    );
    let shown: f64 = mm(1.5875).parse().unwrap();
    assert_eq!(op["heights"]["step_down"], shown);
    assert_eq!(op["kind"]["pocket"]["stepover"], 0.4);
    assert!(f.changed().is_empty());
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
    f.click("Undo");
    assert_eq!(f.pocket(), before);
    assert!(f.shown(LOAD));
}

/// In inches (M2c.5) the row compares in mm and names the fields in inches; *Load from
/// library* shows the preset's values in inches and the apply sends them as the mm display
/// would, exactly.
#[test]
fn load_from_library_in_inches_sends_the_presets_values() {
    use crate::units::Units;
    let mut f = Fixture::new(&[flat6(vec![aluminium()])]);
    let mut s = Script::new(&mut f.h);
    s.click("Job");
    s.click(crate::prefs::PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::Units,
    ));
    s.choose(crate::prefs::UNITS, Units::Inch.text());
    s.click(crate::prefs::APPLY);
    f.click("Operation pocket");
    f.h.get_by_label_contains(
        "Not your library tool flat6's preset for aluminium: Spindle (rpm), Cut feed \
         (in/min), Step down (in)",
    );
    let n = f.ran().len();
    f.click(LOAD);
    assert_eq!(f.value("/feeds/cut"), "59.0551");
    assert_eq!(f.value("/heights/step_down"), "0.0625");
    assert_eq!(
        f.changed(),
        ["Cut feed (in/min)", "Spindle (rpm)", "Step down (in)"]
    );
    f.h.get_by_label("The same as your library tool flat6's preset for aluminium");
    f.click("Apply operation");
    assert_eq!(f.ran()[n..], ["op.update"]);
    let op = f.pocket();
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 12000.0, "cut": 1500.0, "plunge": 300.0 })
    );
    let shown: f64 = mm(1.5875).parse().unwrap();
    assert_eq!(op["heights"]["step_down"], shown);
    assert!(f.changed().is_empty());
}

/// *Save to library* asks first (running nothing); the prompt's Cancel saves nothing; its
/// confirm stores the operation's values, as the fields hold them, as the library tool's preset
/// for the material, and the job and its tool stay as they were.
#[test]
fn save_to_library_asks_then_changes_only_the_library() {
    let acrylic = preset(
        json!({ "plastic": { "kind": "acrylic" } }),
        8000.0,
        2844.0,
        600.0,
        1.0,
        2.0,
    );
    let mut f = Fixture::new(&[flat6(vec![aluminium(), acrylic.clone()])]);
    f.type_into("Cut feed (mm/min)", "1100");
    let job = f.job();
    let before = f.stored();
    let n = f.ran().len();
    f.click(SAVE);
    assert_eq!(f.ran().len(), n, "the button only asks");
    f.h.get_by_label("Save the preset for aluminium to flat6?");
    f.h.get_by_label_contains(
        "18000 rpm, cut 1100 and plunge 300 mm/min, step down 2 mm, stepover 2.4 mm",
    );
    f.h.get_by_label_contains("Undo does not take this back");
    f.click(CANCEL);
    assert_eq!(f.ran().len(), n);
    assert!(!f.shown(CONFIRM));
    assert_eq!(f.stored(), before);

    f.click(SAVE);
    f.click(CONFIRM);
    assert_eq!(f.ran()[n..], ["tools.check"]);
    let stored = f.stored();
    let presets = stored["tools"][0]["presets"].as_array().unwrap().clone();
    assert_eq!(
        presets,
        [
            preset(json!("aluminium"), 18000.0, 1100.0, 300.0, 2.0, 2.4),
            acrylic
        ]
    );
    assert_eq!(
        f.h.state().tool_library().tools[0]["presets"],
        json!(presets)
    );
    // The job is as it was: the cut feed typed waits in the editor, its tool kept its presets.
    assert_eq!(f.job(), job);
    assert_eq!(f.value("/feeds/cut"), "1100");
    // The editor's values are the library's preset now: no button.
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
    f.h.get_by_label("The same as your library tool flat6's preset for aluminium");
}

/// The library tool without a preset for the stock's material: only *Save as preset for
/// aluminium*, disabled while the operation gives no stepover (the pocket's emptied) and no
/// preset has one to keep, then saving the preset after the prompt.
#[test]
fn without_a_preset_only_save_is_offered() {
    let wood = preset(
        json!({ "wood": { "kind": "pine" } }),
        9000.0,
        2000.0,
        500.0,
        3.0,
        3.0,
    );
    let mut f = Fixture::new(&[flat6(vec![wood.clone()])]);
    assert!(!f.shown(LOAD) && f.shown(SAVE));
    f.h.get_by_label("Your library tool flat6 has no preset for aluminium");
    assert!(!f.h.get_by_label(SAVE).accesskit_node().is_disabled());
    f.type_into("Stepover (× Ø)", "");
    assert!(f.h.get_by_label(SAVE).accesskit_node().is_disabled());
    f.type_into("Stepover (× Ø)", "0.5");
    assert!(!f.h.get_by_label(SAVE).accesskit_node().is_disabled());
    f.click(SAVE);
    f.click(CONFIRM);
    let presets = f.stored()["tools"][0]["presets"].clone();
    assert_eq!(
        presets,
        json!([
            wood,
            preset(json!("aluminium"), 18000.0, 1000.0, 300.0, 2.0, 3.0)
        ])
    );
    // The library tool has the preset now, and it holds the operation's values.
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
}

/// What the buttons show beside their accessibility names: *Load from library* and *Save to
/// library* where the values differ, *Save as preset for <material>* without a preset, none
/// where they match.
#[test]
fn the_buttons_say_what_they_do() {
    let texts = |feeds: &LibraryFeeds| -> Vec<(String, String)> {
        match feeds_row(feeds, Ok(()), crate::units::Units::Mm).kind {
            crate::form::Kind::Buttons(b) => b.into_iter().map(|b| (b.text, b.name)).collect(),
            _ => panic!("no buttons"),
        }
    };
    let pair = |t: &str, n: &str| (t.to_owned(), n.to_owned());
    let lib = vec![flat6(vec![aluminium()])];
    let mut form = values(&[
        ("/tool", "flat6"),
        ("/feeds/rpm", "18000"),
        ("/feeds/cut", "1000"),
        ("/feeds/plunge", "300"),
    ]);
    let al = library_feeds(&job_with(json!("aluminium")), &lib, 0, "drill", &form).unwrap();
    assert_eq!(
        texts(&al),
        [
            pair("Load from library", LOAD),
            pair("Save to library", SAVE)
        ]
    );
    let pcb = library_feeds(&job_with(json!("pcb")), &lib, 0, "drill", &form).unwrap();
    assert_eq!(texts(&pcb), [pair("Save as preset for pcb", SAVE)]);
    form.insert("/feeds/rpm".into(), "12000".into());
    form.insert("/feeds/cut".into(), "1500".into());
    let same = library_feeds(&job_with(json!("aluminium")), &lib, 0, "drill", &form).unwrap();
    assert!(texts(&same).is_empty());
    // Without a settings store, Save says why it cannot keep the library.
    let row = feeds_row(&al, Err("no store"), crate::units::Units::Mm);
    let crate::form::Kind::Buttons(b) = row.kind else {
        panic!("no buttons")
    };
    assert_eq!(b[1].why_not.as_deref(), Some("no store"));
    assert_eq!(b[0].why_not, None);
}

/// A tool not in the library: no row at all.
#[test]
fn a_tool_not_in_the_library_has_no_buttons() {
    let mut other = flat6(vec![aluminium()]);
    other["id"] = json!("flat6-mine");
    let f = Fixture::new(&[other]);
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
    assert!(f.h.query_by_label_contains("your library tool").is_none());
    f.h.get_by_label("Cut feed (mm/min)");
}

/// The stock's material chooses the preset compared: the pocket's values match the aluminium
/// preset (no button), not the oak one (both buttons, Load filling the oak values in), and a
/// material without a preset offers only Save.
#[test]
fn the_material_switches_the_preset_compared() {
    let oak = json!({ "wood": { "kind": "oak" } });
    let mine = preset(json!("aluminium"), 18000.0, 1000.0, 300.0, 2.0, 2.4);
    let mut f = Fixture::new(&[flat6(vec![
        mine,
        preset(oak.clone(), 9000.0, 2000.0, 500.0, 3.0, 3.0),
    ])]);
    assert!(!f.shown(LOAD) && !f.shown(SAVE));
    f.h.get_by_label("The same as your library tool flat6's preset for aluminium");
    f.material(oak);
    assert!(f.shown(LOAD) && f.shown(SAVE));
    f.h.get_by_label_contains("Not your library tool flat6's preset for wood (oak)");
    f.click(LOAD);
    assert_eq!(f.value("/feeds/rpm"), "9000");
    assert_eq!(f.value("/kind/pocket/stepover"), "0.5");
    f.material(json!("pcb"));
    assert!(!f.shown(LOAD) && f.shown(SAVE));
    f.h.get_by_label("Your library tool flat6 has no preset for pcb");
}

/// M2h.2: the library feeds compare with the closest preset, as a new operation takes it: a
/// stock of oak against the library's birch preset (the same class, another kind); Load fills
/// the birch values in, and Save adds a preset for oak beside it, keeping the birch one.
#[test]
fn the_feeds_compare_with_the_closest_preset() {
    let oak = json!({ "wood": { "kind": "oak" } });
    let birch = json!({ "wood": { "kind": "birch" } });
    let mut f = Fixture::new(&[flat6(vec![
        aluminium(),
        preset(birch.clone(), 9000.0, 2000.0, 500.0, 3.0, 3.0),
    ])]);
    f.material(oak.clone());
    assert!(f.shown(LOAD) && f.shown(SAVE));
    f.h.get_by_label_contains("Not your library tool flat6's preset for wood (birch)");
    f.click(LOAD);
    assert_eq!(f.value("/feeds/rpm"), "9000");
    // Another class (pcb) has none: only Save.
    f.material(json!("pcb"));
    assert!(!f.shown(LOAD) && f.shown(SAVE));
    // The library's feeds by the same function: the preset found is birch, the material saved
    // the stock's.
    let job = job_with(oak.clone());
    let lib = [flat6(vec![preset(
        birch.clone(),
        9000.0,
        2000.0,
        500.0,
        3.0,
        3.0,
    )])];
    let v = values(&[
        ("/tool", "flat6"),
        ("/feeds/rpm", "9000"),
        ("/feeds/cut", "2000"),
        ("/feeds/plunge", "500"),
        ("/heights/step_down", "3"),
        ("/kind/pocket/stepover", "0.5"),
    ]);
    let feeds = library_feeds(&job, &lib, 0, "pocket", &v).expect("feeds");
    assert_eq!(feeds.preset_material, Some(birch));
    assert_eq!(feeds.save.expect("saves")["material"], oak);
}

/// M2i.8: the feeds row follows the job tool's link. With two libraries that hold a tool of
/// one id, a job tool from a library is compared with that library's tool (a renamed copy
/// through its `library_id`); a job tool of the job's own has a row only while exactly one
/// offered library tool has its id.
#[test]
fn the_feeds_follow_the_tools_link() {
    let of = |library: &str, cut: f64| {
        let mut t = flat6(vec![preset(
            json!("aluminium"),
            12000.0,
            cut,
            300.0,
            1.5,
            2.4,
        )]);
        t["library"] = json!(library);
        t
    };
    let libs = vec![of("Shop", 1500.0), of("Bench", 900.0)];
    let form = |tool: &str| {
        values(&[
            ("/tool", tool),
            ("/feeds/rpm", "12000"),
            ("/feeds/cut", "1500"),
            ("/feeds/plunge", "300"),
        ])
    };
    let cut = |f: &LibraryFeeds| f.preset.as_ref().and_then(|p| p.get("/feeds/cut").cloned());

    // From Bench: Bench's tool, though Shop's comes first.
    let mut job = job_with(json!("aluminium"));
    job["tools"][0]["library"] = json!("Bench");
    let f = library_feeds(&job, &libs, 0, "pocket", &form("flat6")).unwrap();
    assert_eq!(f.library.as_deref(), Some("Bench"));
    assert_eq!(f.tool, "flat6");
    assert_eq!(cut(&f).as_deref(), Some("900"));

    // A renamed copy is found through its `library_id`.
    let mut renamed = job_with(json!("aluminium"));
    renamed["tools"][0]["id"] = json!("flat6-2");
    renamed["tools"][0]["library"] = json!("Shop");
    renamed["tools"][0]["library_id"] = json!("flat6");
    let f = library_feeds(&renamed, &libs, 0, "pocket", &form("flat6-2")).unwrap();
    assert_eq!(
        (f.library.as_deref(), f.tool.as_str()),
        (Some("Shop"), "flat6")
    );
    assert_eq!(cut(&f).as_deref(), Some("1500"));

    // From a library that is not offered, or that lost the tool: no row.
    let mut gone = job_with(json!("aluminium"));
    gone["tools"][0]["library"] = json!("Elsewhere");
    assert_eq!(
        library_feeds(&gone, &libs, 0, "pocket", &form("flat6")),
        None
    );
    let mut lost = job_with(json!("aluminium"));
    lost["tools"][0]["library"] = json!("Shop");
    lost["tools"][0]["library_id"] = json!("other");
    assert_eq!(
        library_feeds(&lost, &libs, 0, "pocket", &form("flat6")),
        None
    );

    // The job's own tool: two libraries hold its id, so it is no one's; with one, that one.
    let own = job_with(json!("aluminium"));
    assert_eq!(
        library_feeds(&own, &libs, 0, "pocket", &form("flat6")),
        None
    );
    let f = library_feeds(&own, &libs[1..], 0, "pocket", &form("flat6")).unwrap();
    assert_eq!(f.library.as_deref(), Some("Bench"));

    // A library tool chosen for a new operation: its own library's.
    let f = library_feeds(&own, &libs, 0, "pocket", &form("library:flat6@Bench")).unwrap();
    assert_eq!(f.library.as_deref(), Some("Bench"));
    assert_eq!(cut(&f).as_deref(), Some("900"));
}
