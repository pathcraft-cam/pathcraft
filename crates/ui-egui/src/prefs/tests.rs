//! M2c.4: the Preferences.

use super::groups::Group;
use super::*;
use crate::harness::FakeDialog;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::units::Units;
use egui::Key;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const LINUXCNC: &str = "generic-linuxcnc-400x300";
const GRBL: &str = "generic-grbl-300x300";

fn every_pref() -> Prefs {
    Prefs {
        tooltips: Tooltips::Long,
        hints: false,
        units: Units::Mm,
        machine: Some(LINUXCNC.to_owned()),
        material: Some(StockMaterial::Wood(Some("MDF".to_owned()))),
        jobs_folder: Some(crate::abs!("/home/u/jobs").to_owned()),
        parts_folder: Some(crate::abs!("/home/u/parts").to_owned()),
        autosave_minutes: 10,
        new_op: OpDefaults::default(),
        library_order: vec!["Shop".to_owned(), "Bench".to_owned()],
        libraries: vec!["Bench".to_owned()],
        ..Prefs::default()
    }
}

struct Fixture {
    h: Harness<'static, Shell>,
    dialog: FakeDialog,
    settings: MemSettings,
}

impl Fixture {
    /// The shell over the pocket's drawing with a fake dialog and a settings store holding
    /// `stored` as [`PREFS_NAME`].
    fn new(stored: Option<&[u8]>) -> Fixture {
        let settings = MemSettings::over(&SharedHost::default());
        if let Some(bytes) = stored {
            settings
                .store
                .borrow_mut()
                .insert(PREFS_NAME.to_owned(), bytes.to_vec());
        }
        let dialog = FakeDialog::default();
        let mut host = MemHost::default();
        host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
        let shell = shell_with(host)
            .with_settings(Box::new(settings.clone()))
            .with_dialog(Box::new(dialog.clone()));
        Fixture {
            h: harness_sized(shell, TALL),
            dialog,
            settings,
        }
    }

    fn script(&mut self) -> Script<'_, 'static> {
        Script::new(&mut self.h)
    }

    fn stored(&self) -> Option<Prefs> {
        let bytes = self.settings.store.borrow().get(PREFS_NAME).cloned()?;
        let (prefs, problems) = Prefs::parse(&bytes);
        assert!(problems.is_empty(), "{problems:?}");
        Some(prefs)
    }

    /// The commands run since `from`, without the reads, with their params.
    fn ran(&self, from: usize) -> Vec<(String, Value)> {
        self.h.state().log()[from..]
            .iter()
            .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
            .map(|r| (r.id.clone(), r.params.clone()))
            .collect()
    }

    fn log_len(&self) -> usize {
        self.h.state().log().len()
    }
}

#[test]
fn preferences_round_trip() {
    let p = every_pref();
    assert_eq!(Prefs::parse(&p.to_bytes()), (p.clone(), Vec::new()));
    let v: Value = serde_json::from_slice(&p.to_bytes()).unwrap();
    assert_eq!(
        v,
        json!({
            "schema": PREFS_SCHEMA,
            "tooltips": "long",
            "hints": false,
            "new_job": {
                "machine": LINUXCNC,
                "material": { "wood": { "kind": "MDF" } },
                "libraries": ["Bench"],
            },
            "folders": { "jobs": crate::abs!("/home/u/jobs"), "parts": crate::abs!("/home/u/parts") },
            "autosave_minutes": 10,
            "tool_libraries": { "order": ["Shop", "Bench"] },
        })
    );
    // The defaults: no new job or folders section.
    let d = Prefs::default();
    let v: Value = serde_json::from_slice(&d.to_bytes()).unwrap();
    assert_eq!(
        v,
        json!({ "schema": PREFS_SCHEMA, "tooltips": "short", "hints": true })
    );
    assert_eq!(Prefs::parse(&d.to_bytes()), (d, Vec::new()));
    // Each material reads back as the job format writes it.
    for m in [
        StockMaterial::Aluminium,
        StockMaterial::Plastic(Some("PMMA".into())),
        StockMaterial::Wood(Some("oak".into())),
        StockMaterial::Pcb,
        StockMaterial::Other("brass".into()),
    ] {
        assert_eq!(StockMaterial::from_value(&m.to_value()), Some(m.clone()));
        let p = Prefs {
            material: Some(m),
            ..Prefs::default()
        };
        assert_eq!(Prefs::parse(&p.to_bytes()).0, p);
    }
    // Keys of a later version are ignored, without a problem.
    let later = br#"{"schema": "pathcraft.prefs/1", "rulers": "on", "hints": false}"#;
    let (p, problems) = Prefs::parse(later);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(!p.hints);
}

/// A file that is not a preferences file gives the defaults with one problem; never a panic.
#[test]
fn a_malformed_file_gives_the_defaults() {
    let big = vec![b' '; MAX_PREFS_BYTES + 1];
    for (bytes, says) in [
        (&big[..], "larger than"),
        (&b"{ not json"[..], "not valid JSON"),
        (&b"[1, 2]"[..], "not a pathcraft.prefs/1 file"),
        (
            &br#"{"schema": "pathcraft.ui/1"}"#[..],
            "not a pathcraft.prefs/1",
        ),
        (&b"\xff\xfe"[..], "not valid JSON"),
        (&b""[..], "not valid JSON"),
    ] {
        let (p, problems) = Prefs::parse(bytes);
        assert_eq!(p, Prefs::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains(says), "{problems:?}");
    }
}

/// A value that is not what its key holds is left at its default, with a problem each; the
/// others are read.
#[test]
fn a_bad_value_is_left_at_its_default() {
    let long = "x".repeat(MAX_PATH_BYTES + 1);
    let long_name = "m".repeat(MAX_NAME_CHARS + 1);
    let too_many: Vec<String> = (0..=pathcraft_engine::libraries::MAX_LIBRARY_FILES)
        .map(|i| format!("L{i}"))
        .collect();
    let cases: Vec<(Value, &str)> = vec![
        (json!({ "tooltips": "soon" }), "`tooltips`"),
        (json!({ "tooltips": 3 }), "`tooltips`"),
        (json!({ "hints": 1 }), "`hints`"),
        (json!({ "new_job": [] }), "`new_job`"),
        (json!({ "folders": "here" }), "`folders`"),
        (json!({ "new_job": { "machine": "" } }), "default machine"),
        (json!({ "new_job": { "machine": 7 } }), "default machine"),
        (
            json!({ "new_job": { "machine": long_name } }),
            "default machine",
        ),
        (
            json!({ "new_job": { "machine": "a\u{7}b" } }),
            "default machine",
        ),
        (
            json!({ "new_job": { "material": "steel" } }),
            "default material",
        ),
        // The autosave interval (M2i.10): whole minutes from 0 (off) to 60.
        (json!({ "autosave_minutes": 61 }), "autosave interval"),
        (json!({ "autosave_minutes": -1 }), "autosave interval"),
        (json!({ "autosave_minutes": 1.5 }), "autosave interval"),
        (json!({ "autosave_minutes": "5" }), "autosave interval"),
        // A wood without a kind is any wood (M2h.2); a field other than `kind` is not.
        (
            json!({ "new_job": { "material": { "wood": { "grain": 1 } } } }),
            "default material",
        ),
        (
            json!({ "new_job": { "material": { "wood": { "kind": " " } } } }),
            "default material",
        ),
        (
            json!({ "new_job": { "material": { "other": "" } } }),
            "default material",
        ),
        (
            json!({ "new_job": { "material": { "pcb": null, "wood": 1 } } }),
            "default material",
        ),
        (
            json!({ "new_job": { "material": null } }),
            "default material",
        ),
        (
            json!({ "folders": { "jobs": "relative/dir" } }),
            "jobs folder",
        ),
        (
            json!({ "folders": { "parts": format!("/{long}") } }),
            "parts folder",
        ),
        (json!({ "folders": { "parts": true } }), "parts folder"),
        // The tool libraries' order and a new job's default libraries (M2i.9): lists of
        // names a library can have, none twice, at most as many as a job lists.
        (json!({ "tool_libraries": 5 }), "`tool_libraries`"),
        (
            json!({ "tool_libraries": { "order": "x" } }),
            "order of the tool libraries",
        ),
        (
            json!({ "tool_libraries": { "order": [1] } }),
            "order of the tool libraries",
        ),
        (
            json!({ "tool_libraries": { "order": ["A", "A"] } }),
            "order of the tool libraries",
        ),
        (
            json!({ "tool_libraries": { "order": [long_name] } }),
            "order of the tool libraries",
        ),
        (
            json!({ "tool_libraries": { "order": too_many } }),
            "order of the tool libraries",
        ),
        (
            json!({ "new_job": { "libraries": ["a\u{1}b"] } }),
            "default tool libraries",
        ),
        (
            json!({ "new_job": { "libraries": [""] } }),
            "default tool libraries",
        ),
        (
            json!({ "new_job": { "libraries": ["Shop", "Shop"] } }),
            "default tool libraries",
        ),
        (
            json!({ "new_job": { "libraries": "Shop" } }),
            "default tool libraries",
        ),
    ];
    for (mut v, says) in cases {
        v["schema"] = json!(PREFS_SCHEMA);
        // A good value beside the bad one is read all the same.
        if v.get("tooltips").is_none() {
            v["tooltips"] = json!("at_once");
        }
        let (p, problems) = Prefs::parse(v.to_string().as_bytes());
        assert_eq!(problems.len(), 1, "{v}: {problems:?}");
        assert!(problems[0].contains(says), "{v}: {problems:?}");
        let expect = if v["tooltips"] == "at_once" {
            Tooltips::AtOnce
        } else {
            Tooltips::Short
        };
        assert_eq!(p.tooltips, expect, "{v}");
        assert_eq!(
            Prefs {
                tooltips: Tooltips::Short,
                ..p
            },
            Prefs::default(),
            "{v}"
        );
    }
}

/// A file that cannot be read, or that has bad values, is a start-up notice; the default
/// machine missing from the library is one too, and a new job is for the first machine.
#[test]
fn problems_with_the_stored_preferences_are_start_up_notices() {
    let f = Fixture::new(Some(b"{ not json"));
    let notices = f.h.state().notices().join("\n");
    assert!(
        notices.contains("preferences (prefs.json) are not valid JSON"),
        "{notices}"
    );
    assert_eq!(f.h.state().prefs(), &Prefs::default());

    let p = Prefs {
        machine: Some("no-such-machine".to_owned()),
        ..Prefs::default()
    };
    let mut f = Fixture::new(Some(&p.to_bytes()));
    let notices = f.h.state().notices().join("\n");
    assert!(
        notices.contains("no-such-machine, is not in the machine library"),
        "{notices}"
    );
    let from = f.log_len();
    f.script().click("New job");
    assert_eq!(f.ran(from)[0].1["machine"], GRBL);
}

/// The stored default machine is the one *New job* and the start screen's *Start a new job*
/// run `job.new` for; the material is the one a new setup's editor starts with, sent in its
/// `job.edit`.
#[test]
fn new_job_uses_the_stored_defaults() {
    // No tool libraries in this store: no default libraries (prefs/groups/tests.rs has them).
    let p = Prefs {
        library_order: Vec::new(),
        libraries: Vec::new(),
        ..every_pref()
    };
    let mut f = Fixture::new(Some(&p.to_bytes()));
    assert!(
        f.h.state().notices().is_empty(),
        "{:?}",
        f.h.state().notices()
    );
    let from = f.log_len();
    f.script().click("Start a new job");
    let ran = f.ran(from);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].0, "job.new");
    assert_eq!(ran[0].1["machine"], LINUXCNC);
    let from = f.log_len();
    // Over the new job, which has no file yet, after the prompt.
    let mut s = f.script();
    s.click("New job");
    s.click(crate::basics::DONT_SAVE);
    let ran = f.ran(from);
    assert_eq!(ran.len(), 1, "{ran:?} {:?}", f.h.state().problem_lines());
    assert_eq!(ran[0].1["machine"], LINUXCNC);

    let mut s = f.script();
    s.click("Add setup");
    for (axis, size) in [("x", "80"), ("y", "60"), ("z", "15")] {
        s.type_into(&format!("Stock size (mm) {axis}"), size);
    }
    s.click("Origin: top front left corner");
    let from = s.shell().log().len();
    s.click(crate::editors::ADD_PROPERTIES);
    let ran = f.ran(from);
    let (id, params) = ran.last().unwrap();
    assert_eq!(id, "job.edit");
    assert_eq!(
        params["patch"][0]["value"]["stock"]["material"],
        json!({ "wood": { "kind": "MDF" } })
    );
    assert_eq!(
        f.h.state().job().unwrap()["setups"][0]["stock"]["material"],
        json!({ "wood": { "kind": "MDF" } })
    );
}

/// The dialog's controls: Cancel drops what it shows; Apply applies and stores it, running no
/// command; New job then uses the defaults through its usual commands.
#[test]
fn the_dialog_applies_on_apply_and_drops_on_cancel() {
    let mut f = Fixture::new(None);
    let start = f.log_len();
    let mut s = f.script();
    s.click(PREFERENCES);
    assert!(s.shell().prefs_open());
    s.click(&groups::group_label(Group::Appearance));
    s.choose(TOOLTIPS, Tooltips::AtOnce.text());
    s.click(&groups::group_label(Group::Machines));
    s.choose(MACHINE, LINUXCNC);
    s.click(CANCEL);
    assert!(!s.shell().prefs_open());
    assert_eq!(s.shell().prefs(), &Prefs::default());

    s.click(PREFERENCES);
    assert_eq!(
        crate::harness::Queryable::query_by_label(&*s.h, MATERIAL_NAME).map(|_| ()),
        None
    );
    s.click(&groups::group_label(Group::Appearance));
    s.choose(TOOLTIPS, Tooltips::AtOnce.text());
    s.click(HINTS);
    s.click(&groups::group_label(Group::Machines));
    s.choose(MACHINE, LINUXCNC);
    s.click(&groups::group_label(Group::NewJobs));
    s.choose(MATERIAL, "Plastic");
    // A plastic's kind is optional (M2h.2): Apply does not wait for it.
    assert!(!s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.type_into(MATERIAL_NAME, "PMMA");
    assert!(!s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.click(&groups::group_label(Group::General));
    s.choose(AUTOSAVE, "Every 15 minutes");
    s.click(APPLY);
    assert!(!s.shell().prefs_open());
    let expect = Prefs {
        tooltips: Tooltips::AtOnce,
        hints: false,
        units: Units::Mm,
        machine: Some(LINUXCNC.to_owned()),
        material: Some(StockMaterial::Plastic(Some("PMMA".to_owned()))),
        jobs_folder: None,
        parts_folder: None,
        autosave_minutes: 15,
        new_op: OpDefaults::default(),
        ..Prefs::default()
    };
    assert_eq!(s.shell().prefs(), &expect);
    assert_eq!(s.h.ctx.global_style().interaction.tooltip_delay, 0.0);
    assert!(!hints_shown(&s.h.ctx));
    // None of it ran a command: the first frame's, and nothing since.
    assert_eq!(f.log_len(), start);
    assert_eq!(f.stored(), Some(expect));
    let from = f.log_len();
    f.script().click("New job");
    assert_eq!(
        f.ran(from),
        [(
            "job.new".to_owned(),
            json!({ "machine": LINUXCNC, "discard": false })
        )]
    );
}

/// The hints of an editor's fields go with the preference: they are in the fields' tooltips
/// and descriptions (M2d.3), never lines under them, and without hints the fields keep their
/// labels.
#[test]
fn hidden_hints_leave_the_fields() {
    const HINT: &str = "Its length along X, Y and Z, each above 0";
    const FIELD: &str = "Stock size (mm) x";
    let mut f = Fixture::new(None);
    let mut s = f.script();
    s.click("New job");
    s.click("Add setup");
    assert!(s.h.query_by_label(HINT).is_none(), "a hint under the field");
    assert!(crate::harness::description(s.h, FIELD).starts_with(HINT));
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Appearance));
    s.click(HINTS);
    s.click(APPLY);
    assert!(!crate::harness::description(s.h, FIELD).contains(HINT));
    s.h.get_by_label(FIELD);
}

/// The folders: each Choose… asks the folder dialog, starting where the dialogs of its kind
/// start; Open… and Import part… then start in them; Save as… of a job without a file starts
/// in the jobs folder. A relative answer is refused in the dialog; Clear sets none again.
#[test]
fn the_folders_start_the_file_dialogs() {
    let mut f = Fixture::new(None);
    let dialog = f.dialog.clone();
    let mut s = f.script();
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Files));
    dialog.pick(crate::abs!("/w/jobs"));
    s.click(CHOOSE_JOBS);
    dialog.pick("relative/parts");
    s.click(CHOOSE_PARTS);
    s.h.get_by_label_contains("not absolute");
    dialog.pick(crate::abs!("/w/parts"));
    s.click(CHOOSE_PARTS);
    s.click(APPLY);
    {
        let asked = dialog.folders_asked.borrow();
        assert_eq!(asked.len(), 3);
        assert!(asked.iter().all(|r| r.filters.is_empty()));
        assert_eq!(asked[0].directory, None);
        assert_eq!(asked[0].title, "Choose the jobs folder");
    }
    assert_eq!(
        s.shell().prefs().jobs_folder.as_deref(),
        Some(crate::abs!("/w/jobs"))
    );
    assert_eq!(
        s.shell().prefs().parts_folder.as_deref(),
        Some(crate::abs!("/w/parts"))
    );

    // The dialogs start there.
    s.click("Open…");
    s.click("New job");
    s.click("Geometry");
    s.click("Import part…");
    s.click("Job");
    s.click("Save as…");
    {
        let asked = dialog.asked.borrow();
        let dirs: Vec<Option<&str>> = asked.iter().map(|(_, r)| r.directory.as_deref()).collect();
        assert_eq!(
            dirs,
            [
                Some(crate::abs!("/w/jobs")),
                Some(crate::abs!("/w/parts")),
                Some(crate::abs!("/w/jobs"))
            ]
        );
    }
    // Choose… starts in the folder set; Clear sets none.
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Files));
    s.click(CHOOSE_PARTS);
    assert_eq!(
        dialog.folders_asked.borrow()[3].directory.as_deref(),
        Some(crate::abs!("/w/parts"))
    );
    s.click(CLEAR_JOBS);
    s.click(APPLY);
    assert_eq!(s.shell().prefs().jobs_folder, None);
    assert_eq!(
        s.shell().prefs().parts_folder.as_deref(),
        Some(crate::abs!("/w/parts"))
    );
    // A job saved to a file: Save as… starts beside it, Open… there too without a jobs folder.
    dialog.pick(crate::abs!("/w/saved/job.json"));
    s.click("Save as…");
    s.click("Save as…");
    s.click("Open…");
    let asked = dialog.asked.borrow();
    let n = asked.len();
    assert_eq!(
        asked[n - 2].1.directory.as_deref(),
        Some(crate::abs!("/w/saved"))
    );
    assert_eq!(
        asked[n - 1].1.directory.as_deref(),
        Some(crate::abs!("/w/saved"))
    );
}

/// Ctrl+, opens the dialog, but not while typing in a field; no other key fires while it is
/// open; Escape closes it as Cancel does.
#[test]
fn ctrl_comma_opens_the_dialog_when_not_typing() {
    let mut f = Fixture::new(None);
    let mut s = f.script();
    // The job's name field (the inspector's job editor, with nothing selected).
    s.click("New job");
    s.click("Job name");
    s.key(PREFERENCES, Modifiers::COMMAND, Key::Comma);
    assert!(!s.shell().prefs_open());
    s.key("Escape", Modifiers::NONE, Key::Escape);
    s.key(PREFERENCES, Modifiers::COMMAND, Key::Comma);
    assert!(s.shell().prefs_open());
    s.key("collapse", Modifiers::COMMAND, Key::B);
    assert!(!s.shell().is_collapsed(crate::panels::Pane::Tree));
    s.click(&groups::group_label(Group::Appearance));
    s.choose(TOOLTIPS, Tooltips::Long.text());
    s.key("Escape", Modifiers::NONE, Key::Escape);
    assert!(!s.shell().prefs_open());
    assert_eq!(s.shell().prefs(), &Prefs::default());
    // The ribbon's button names the key.
    let ctx = egui::Context::default();
    ctx.set_os(egui::os::OperatingSystem::Nix);
    assert_eq!(
        crate::actions::shortcut_text(&ctx, PREFERENCES).as_deref(),
        Some("Ctrl+Comma")
    );
}

/// A store that cannot be written is a warning (`prefs_not_saved`); the preferences apply all
/// the same. Without a settings store they apply for the session, and the dialog says so.
#[test]
fn preferences_that_cannot_be_stored_are_a_warning() {
    let mut f = Fixture::new(None);
    *f.settings.fail.borrow_mut() = Some("disk full".to_owned());
    let mut s = f.script();
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Appearance));
    s.choose(TOOLTIPS, Tooltips::Long.text());
    s.click(APPLY);
    assert_eq!(s.shell().prefs().tooltips, Tooltips::Long);
    let warned = s
        .shell()
        .messages()
        .current()
        .iter()
        .filter(|m| m.code == code::PREFS_NOT_SAVED)
        .count();
    assert_eq!(warned, 1);

    let mut h = harness_sized(shell_with(MemHost::default()), TALL);
    let mut s = Script::new(&mut h);
    s.click(PREFERENCES);
    s.h.get_by_label_contains("No settings store here");
    // Without a file dialog the folders cannot be chosen.
    s.click(&groups::group_label(Group::Files));
    assert!(s.h.get_by_label(CHOOSE_JOBS).accesskit_node().is_disabled());
    s.click(&groups::group_label(Group::Machines));
    s.choose(MACHINE, LINUXCNC);
    s.click(APPLY);
    s.click("New job");
    assert_eq!(s.shell().job().unwrap()["machine"]["ref"]["id"], LINUXCNC);
}

/// M2c.5: the display units are an additive key: a file without it is in mm (a file of
/// M2c.4, and the defaults, which leave it out), `"inch"` reads back, and the stored file of mm
/// is what it was before the key existed.
#[test]
fn display_units_round_trip_and_default_to_mm() {
    let old = br#"{"schema": "pathcraft.prefs/1", "tooltips": "short", "hints": true}"#;
    let (p, problems) = Prefs::parse(old);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(p.units, Units::Mm);
    assert_eq!(p, Prefs::default());
    let inch = Prefs {
        units: Units::Inch,
        ..Prefs::default()
    };
    let v: Value = serde_json::from_slice(&inch.to_bytes()).unwrap();
    assert_eq!(
        v,
        json!({ "schema": PREFS_SCHEMA, "tooltips": "short", "hints": true, "units": "inch" })
    );
    assert_eq!(Prefs::parse(&inch.to_bytes()), (inch, Vec::new()));
    let mm: Value = serde_json::from_slice(&Prefs::default().to_bytes()).unwrap();
    assert!(mm.get("units").is_none(), "{mm}");
    let explicit = br#"{"schema": "pathcraft.prefs/1", "units": "mm"}"#;
    assert_eq!(Prefs::parse(explicit), (Prefs::default(), Vec::new()));
}

/// Unknown display units are no silent fallback: a start-up notice, and the dialog says under
/// its choice that lengths show in mm until units are applied; applying clears it.
#[test]
fn unknown_display_units_are_reported() {
    for bad in [json!("furlong"), json!("in"), json!(25.4), json!(null)] {
        let file = json!({ "schema": PREFS_SCHEMA, "units": bad });
        let (p, problems) = Prefs::parse(file.to_string().as_bytes());
        assert_eq!(p.units, Units::Mm, "{bad}");
        assert_eq!(problems.len(), 1, "{bad}: {problems:?}");
        assert!(problems[0].contains("display units"), "{problems:?}");
    }
    let stored = json!({ "schema": PREFS_SCHEMA, "units": "furlong" }).to_string();
    let mut f = Fixture::new(Some(stored.as_bytes()));
    assert!(
        f.h.state()
            .notices()
            .iter()
            .any(|n| n.contains("\"furlong\"") && n.contains("mm")),
        "{:?}",
        f.h.state().notices()
    );
    assert_eq!(f.h.state().units(), Units::Mm);
    let mut s = f.script();
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Units));
    s.h.get_by_label_contains("The stored display units value (`units`) is \"furlong\"");
    // Applied as they are (mm), the units are written over the unknown ones.
    s.click(APPLY);
    assert_eq!(f.stored().map(|p| p.units), Some(Units::Mm));
    let mut s = f.script();
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::Units));
    s.choose(UNITS, "Inches");
    s.click(APPLY);
    assert_eq!(s.shell().units(), Units::Inch);
    s.click(PREFERENCES);
    assert!(
        s.h.query_by_label_contains("The stored display units")
            .is_none()
    );
    s.click(CANCEL);
    assert_eq!(f.stored().map(|p| p.units), Some(Units::Inch));
}

/// M2h.2: the default stock material's wood or plastic needs no kind: none reads and writes
/// as `{}`, and an empty kind in the dialog is none; another material still needs its name.
#[test]
fn a_default_wood_or_plastic_needs_no_kind() {
    use serde_json::json;
    for (m, v) in [
        (StockMaterial::Wood(None), json!({ "wood": {} })),
        (StockMaterial::Plastic(None), json!({ "plastic": {} })),
        (
            StockMaterial::Wood(Some("oak".into())),
            json!({ "wood": { "kind": "oak" } }),
        ),
    ] {
        assert_eq!(m.to_value(), v);
        assert_eq!(StockMaterial::from_value(&v), Some(m));
    }
    assert_eq!(
        StockMaterial::of_choice("wood", " "),
        Ok(StockMaterial::Wood(None))
    );
    assert_eq!(
        StockMaterial::of_choice("plastic", "PMMA"),
        Ok(StockMaterial::Plastic(Some("PMMA".into())))
    );
    assert!(StockMaterial::of_choice("other", "").is_err());
    // An empty kind in a file is no valid name, as before.
    assert_eq!(
        StockMaterial::from_value(&json!({ "wood": { "kind": "" } })),
        None
    );
}

/// M2i.9 (the lead's B2 on #600): preferences with every value at its cap (both lists of
/// library names full of the longest names, four-byte characters; the longest folders, of
/// characters JSON escapes) are written under [`MAX_PREFS_BYTES`] and read back whole.
#[test]
fn preferences_at_every_cap_round_trip() {
    let names = |c: char| -> Vec<String> {
        (0..pathcraft_engine::libraries::MAX_LIBRARY_FILES)
            .map(|i| {
                let tag = i.to_string();
                let fill: String = std::iter::repeat_n(c, MAX_NAME_CHARS - tag.len()).collect();
                format!("{tag}{fill}")
            })
            .collect()
    };
    let folder = |c: char| -> String {
        let mut f = crate::abs!("/").to_owned();
        while f.len() + c.len_utf8() <= MAX_PATH_BYTES {
            f.push(c);
        }
        f
    };
    let p = Prefs {
        machine: Some("\u{1F527}".repeat(MAX_NAME_CHARS)),
        material: Some(StockMaterial::Other("\u{1F333}".repeat(MAX_NAME_CHARS))),
        jobs_folder: Some(folder('"')),
        parts_folder: Some(folder('\\')),
        library_order: names('\u{1F6E0}'),
        libraries: names('\u{6F22}'),
        ..every_pref()
    };
    let bytes = p.to_bytes();
    assert!(bytes.len() <= MAX_PREFS_BYTES, "{} bytes", bytes.len());
    assert_eq!(Prefs::parse(&bytes), (p, Vec::new()));
}

/// The *About PathCraft* group (M2l.25) shows the version and licence and, for the fonts
/// PathCraft carries (D153), the Hershey Fonts notice in full, as read-only text.
#[test]
fn the_about_group_shows_the_version_and_the_hershey_notice() {
    let mut f = Fixture::new(None);
    let mut s = f.script();
    s.click(PREFERENCES);
    s.click(&groups::group_label(Group::About));
    s.h.get_by_label(&groups::about_version());
    s.h.get_by_label_contains("MIT OR Apache-2.0");
    s.h.get_by_label(&groups::about_fonts());
    let notice =
        s.h.get_by_label(pathcraft_engine::bundled_fonts::HERSHEY_NOTICE);
    // Read-only: a label, not a text field.
    assert_eq!(notice.accesskit_node().role(), egui::accesskit::Role::Label);
    for part in ["A. V. Hershey", "James Hurt", "Cognition, Inc.", "NTIS"] {
        assert!(
            pathcraft_engine::bundled_fonts::HERSHEY_NOTICE.contains(part),
            "{part}"
        );
    }
    s.h.get_by_label(pathcraft_engine::bundled_fonts::EMS_OFL);
    // The search finds the group by its words.
    assert_eq!(groups::groups_matching("hershey"), [Group::About]);
}
