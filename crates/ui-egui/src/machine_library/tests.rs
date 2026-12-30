//! M2n.1: the machine editors through the shell. A machine made in the machine library's
//! window from nothing runs a corpus job to a verified program (M2n's exit criterion); input
//! the validator refuses (a lowest spindle speed above the highest, a negative travel) is
//! marked when its field is left and never stored or sent; the job's own machine is edited
//! field by field, gains and loses a rotary axis and is saved to the library; a machine that
//! is not the user's is not changed in place; nothing typed is dropped unseen; and the field
//! table reads and writes every machine of the repository's library without changing it.

use super::*;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::job_tree::MACHINE;
use crate::program_bar::CALCULATE_ALL;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");

/// Every machine file of the repository's library.
const MACHINES: [&str; 11] = [
    include_str!("../../../../machines/generic-grbl-300x300.json"),
    include_str!("../../../../machines/generic-grbl-dc-300x180.json"),
    include_str!("../../../../machines/generic-grbl-dc-laser-400x400.json"),
    include_str!("../../../../machines/generic-grbl-trim-600x600.json"),
    include_str!("../../../../machines/generic-grbl-vfd-1000x1000.json"),
    include_str!("../../../../machines/generic-grbl-vfd-laser-800x800.json"),
    include_str!("../../../../machines/generic-linuxcnc-400x300.json"),
    include_str!("../../../../machines/generic-linuxcnc-4axis-400x300.json"),
    include_str!("../../../../machines/generic-linuxcnc-mill-250x150.json"),
    include_str!("../../../../machines/generic-linuxcnc-mill-400x200.json"),
    include_str!("../../../../machines/generic-linuxcnc-vfd-600x900.json"),
];

const DIALECTS: [&str; 4] = ["grbl-1.1", "linuxcnc", "fluidnc", "smoothieware"];

/// `v` as the format reads and writes it (a file's `300` is the format's `300.0`).
fn normal(v: &Value) -> Value {
    let m = pathcraft_job::Machine::from_json(&v.to_string()).expect("a valid machine");
    serde_json::to_value(m).expect("a machine is JSON")
}

fn dialects() -> Vec<String> {
    DIALECTS.iter().map(|d| (*d).to_owned()).collect()
}

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
}

impl Fixture {
    /// The shell over the corpus 07 files and an empty settings store, the corpus job open
    /// and its Machine node selected.
    fn new() -> Fixture {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
        let settings = MemSettings::over(&files);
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
        f.click(MACHINE);
        f
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    fn type_into(&mut self, label: &str, text: &str) {
        let mut s = Script::new(&mut self.h);
        s.type_into(label, text);
        s.leave();
        // What leaving the field marked is drawn with the next frame.
        self.h.run();
    }

    fn choose(&mut self, label: &str, option: &str) {
        Script::new(&mut self.h).choose(label, option);
    }

    fn shell(&self) -> &Shell {
        self.h.state()
    }

    /// The commands run since `from`, by id.
    fn ran(&self, from: usize) -> Vec<String> {
        self.shell().log()[from..]
            .iter()
            .map(|r| r.id.clone())
            .collect()
    }

    /// The machine file stored under `name`, read as the format reads it.
    fn stored(&self, name: &str) -> Option<pathcraft_job::Machine> {
        let bytes = self.settings.store.borrow().get(name).cloned()?;
        let text = String::from_utf8(bytes).ok()?;
        Some(pathcraft_job::Machine::from_json(&text).expect("a stored machine is valid"))
    }

    fn inline(&self) -> Value {
        self.shell().job().expect("a job is open")["machine"]["inline"].clone()
    }

    /// How many problems stand under the fields on screen ("⚠ …").
    fn marks(&self) -> usize {
        self.h.query_all_by_label_contains("⚠").count()
    }

    /// Whether a problem on screen says `words`.
    fn marked(&self, words: &str) -> bool {
        self.h.query_all_by_label_contains(words).count() > 0
    }
}

/// Fills the window's form for a new machine: a GRBL router of 400 × 300 × 70 mm.
fn fill_router(f: &mut Fixture, id: &str) {
    f.type_into("Machine id", id);
    f.type_into("Machine name", "My router 400x300");
    f.choose("Controller dialect", "grbl-1.1");
    f.type_into("Arc tolerance (mm)", "0.002");
    f.choose("Spindle control", "Speed set by the program");
    f.type_into("Lowest speed (rpm)", "8000");
    f.type_into("Highest speed (rpm)", "24000");
    f.click("Spindle turns: clockwise (M3)");
    f.type_into("Spin-up time (s)", "3");
    f.type_into("Highest cut feed (mm/min)", "3000");
    f.type_into("Highest plunge feed (mm/min)", "600");
    f.type_into("Rapid speed (mm/min)", "4000");
    f.choose("Tools are changed", "By hand");
    for (axis, from, to, feed, accel) in [
        ("X", "0", "400", "4000", "400"),
        ("Y", "0", "300", "4000", "400"),
        ("Z", "-70", "0", "800", "150"),
    ] {
        f.type_into(&format!("{axis} travel from (mm)"), from);
        f.type_into(&format!("{axis} travel to (mm)"), to);
        f.type_into(&format!("{axis} highest feed (mm/min)"), feed);
        f.type_into(&format!("{axis} acceleration (mm/s²)"), accel);
    }
    // Where G54's zero is on the table, so that verification checks the travel in machine
    // coordinates and not the program's span alone.
    if f.h.query_by_label("G54 origin (mm) x").is_none() {
        f.click("Advanced machine fields");
    }
    for (axis, at) in [("x", "200"), ("y", "150"), ("z", "-35")] {
        f.type_into(&format!("G54 origin (mm) {axis}"), at);
    }
}

/// M2n's exit criterion: a machine made in the app, from nothing, runs a corpus job to a
/// verified program. It is stored as a machine file every front end reads.
#[test]
fn a_machine_made_in_the_app_runs_a_corpus_job_to_a_verified_program() {
    let mut f = Fixture::new();
    f.click(OPEN);
    assert!(f.shell().machine_window().is_some());
    f.click(NEW);
    fill_router(&mut f, "my-router");
    assert_eq!(f.marks(), 0);
    let from = f.shell().log().len();
    f.click(APPLY);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    assert_eq!(
        f.ran(from),
        ["machine.check", "machine.add", "machine.list", GET]
    );

    // The file every front end looks machines up in, valid as the format reads it.
    let m = f
        .stored("machines/my-router.json")
        .expect("the machine is stored");
    assert_eq!(m.id, "my-router");
    assert_eq!(m.controller.dialect, "grbl-1.1");
    assert_eq!(m.controller.arc_tolerance_mm, Some(0.002));
    assert_eq!((m.spindle.min_rpm, m.spindle.max_rpm), (8000.0, 24000.0));
    assert_eq!(m.axes.len(), 3);
    assert_eq!(m.kinematics.tool_side, ["X", "Y", "Z"]);
    assert_eq!(
        m.wcs_hint.get(&pathcraft_job::WcsRegister::G54),
        Some(&[200.0, 150.0, -35.0])
    );
    // The window shows it as the library holds it, with nothing left to apply.
    assert_eq!(f.shell().machine_window_shown(), Some("my-router"));
    assert!(!f.shell().machine_edits_unapplied());

    // The corpus job on it: calculated, posted for its controller and passed by the oracle.
    f.click(CLOSE);
    assert!(f.shell().machine_window().is_none());
    f.choose("Machine", "my-router");
    assert_eq!(
        f.shell().job().unwrap()["machine"],
        json!({ "ref": { "id": "my-router" } })
    );
    f.click(CALCULATE_ALL);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    assert_eq!(
        f.shell().verdict("top"),
        Some(crate::findings::Verdict::Passed)
    );
    let files = f.shell().program_files("top");
    assert_eq!(files.len(), 1, "one tool, one file");
    let run = f
        .shell()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "job.run")
        .expect("the job ran");
    assert!(run.error.is_none(), "{:?}", run.error);
}

/// Input the validator refuses is marked beside its field when the field is left, in the
/// window: a lowest spindle speed above the highest, a negative travel. Nothing of it is
/// stored, and *Apply* stores nothing while a problem stands.
#[test]
fn invalid_input_is_refused_as_typed_in_the_library_window() {
    let mut f = Fixture::new();
    f.click(OPEN);
    f.click(NEW);
    fill_router(&mut f, "my-router");
    assert!(f.shell().machine_window_problems().is_empty());

    // The lowest speed above the highest: marked as the field is left, by `machine.check`.
    let from = f.shell().log().len();
    f.type_into("Lowest speed (rpm)", "30000");
    assert_eq!(f.ran(from), [CHECK]);
    let problems = f.shell().machine_window_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "/spindle/max_rpm");
    assert!(problems[0].1.contains("min_rpm <= max_rpm"), "{problems:?}");
    assert_eq!(f.marks(), 1);

    // A negative travel beside it: the axis ends before it starts.
    f.type_into("X travel to (mm)", "-400");
    let problems = f.shell().machine_window_problems();
    let keys: Vec<&str> = problems.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["/axes/0/max", "/spindle/max_rpm"]);
    assert!(problems[0].1.contains("not above min"), "{problems:?}");

    // What does not read as a number is marked too, and the validator's marks stay.
    f.type_into("Y highest feed (mm/min)", "fast");
    let keys: Vec<String> = f
        .shell()
        .machine_window_problems()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        keys,
        ["/axes/0/max", "/axes/1/max_feed", "/spindle/max_rpm"]
    );
    f.type_into("Y highest feed (mm/min)", "4000");

    // Apply stores nothing while a problem stands, and says why.
    f.click(APPLY);
    assert!(f.settings.store.borrow().is_empty());
    assert!(f.shell().ws.machines.iter().all(|m| m["id"] != "my-router"));
    let lines = f.shell().problem_lines();
    assert!(
        lines.iter().any(|l| l.contains("invalid_machine")),
        "{lines:?}"
    );
    assert_eq!(f.shell().machine_window_problems().len(), 2);
    assert!(f.shell().machine_edits_unapplied());

    // Corrected, each mark goes as its field is left, and the machine is stored.
    f.type_into("Lowest speed (rpm)", "8000");
    f.type_into("X travel to (mm)", "400");
    assert!(f.shell().machine_window_problems().is_empty());
    f.click(APPLY);
    assert!(f.stored("machines/my-router.json").is_some());
}

/// The job's own machine: *Edit machine in the job* puts the library machine's definition
/// into the job, and its fields are checked by the job's validator as they are left and
/// before the apply; an apply changes the job in one undo step.
#[test]
fn the_jobs_machine_is_edited_in_the_inspector_and_refuses_invalid_input_as_typed() {
    let mut f = Fixture::new();
    let from = f.shell().log().len();
    f.click(EDIT_IN_JOB);
    let ran = f.ran(from);
    assert_eq!(ran[..2], [GET, "job.edit"], "{ran:?}");
    let inline = f.inline();
    assert_eq!(inline["id"], "generic-grbl-300x300");
    let mut library = normal(&serde_json::from_str::<Value>(MACHINES[0]).unwrap());
    library.as_object_mut().unwrap().remove("$schema");
    assert_eq!(inline, library);
    assert!(inline.get("$schema").is_none());

    // A lowest speed above the highest: marked when the field is left, nothing sent.
    let from = f.shell().log().len();
    f.type_into("Lowest speed (rpm)", "30000");
    assert_eq!(f.ran(from), ["job.validate"]);
    assert_eq!(f.marks(), 1);
    assert!(f.marked("min_rpm <= max_rpm"));
    f.click(APPLY_INLINE);
    assert_eq!(f.inline(), inline, "nothing was sent");
    assert!(!f.shell().problem_lines().is_empty());
    f.type_into("Lowest speed (rpm)", "6000");
    assert_eq!(f.marks(), 0);

    // A negative travel.
    f.type_into("Z travel to (mm)", "-90");
    assert_eq!(f.marks(), 1);
    assert!(f.marked("not above min"));
    f.type_into("Z travel to (mm)", "5");

    // Valid: one job.edit, one undo step.
    let from = f.shell().log().len();
    f.click(APPLY_INLINE);
    let ran = f.ran(from);
    assert_eq!(ran[..2], ["job.validate", "job.edit"], "{ran:?}");
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let now = f.inline();
    assert_eq!(now["spindle"]["min_rpm"], json!(6000.0));
    assert_eq!(now["axes"][2]["max"], json!(5.0));
    // Only what was typed changed.
    let mut back = now.clone();
    back["spindle"]["min_rpm"] = inline["spindle"]["min_rpm"].clone();
    back["axes"][2]["max"] = inline["axes"][2]["max"].clone();
    assert_eq!(back, inline);
    f.click("Undo");
    assert_eq!(f.inline(), inline);

    // Back to a machine of the library.
    f.click(MACHINE);
    f.choose("Machine", "generic-linuxcnc-400x300");
    assert_eq!(
        f.shell().job().unwrap()["machine"],
        json!({ "ref": { "id": "generic-linuxcnc-400x300" } })
    );
}

/// A rotary axis is added to the job's machine and taken away again with the axis buttons:
/// they change the form only, the apply sends the axis, and *Reset all* drops one not applied.
#[test]
fn a_rotary_axis_is_added_and_removed() {
    let mut f = Fixture::new();
    f.click(EDIT_IN_JOB);
    let before = f.inline();
    let add = format!("{ADD_ROTARY}A");
    let remove = format!("{REMOVE_AXIS}A");

    // Added to the form only: nothing ran, the job is as it was; its values are required.
    let from = f.shell().log().len();
    f.click(&add);
    assert_eq!(f.ran(from), Vec::<String>::new());
    assert_eq!(f.inline(), before);
    assert!(f.h.query_by_label("A pivot (mm) x").is_some());
    assert!(f.h.query_by_label(&add).is_none());
    assert!(f.h.query_by_label(&format!("{ADD_ROTARY}B")).is_some());

    // *Reset all* drops it.
    f.click("Reset all: machine");
    assert!(f.h.query_by_label("A pivot (mm) x").is_none());
    assert!(f.h.query_by_label(&add).is_some());

    // Added again and filled in, with the work offset it needs; what was typed before the
    // button is kept.
    f.type_into("Machine name", "Router with a rotary axis");
    f.click(&add);
    for (label, text) in [
        ("A highest feed (deg/min)", "7200"),
        ("A acceleration (deg/s²)", "1440"),
        ("A pivot (mm) x", "0"),
        ("A pivot (mm) y", "150"),
        ("A pivot (mm) z", "-60"),
        ("A direction x", "-1"),
        ("A direction y", "0"),
        ("A direction z", "0"),
    ] {
        f.type_into(label, text);
    }
    assert_eq!(f.marks(), 0);
    f.click(APPLY_INLINE);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let now = f.inline();
    assert_eq!(now["name"], "Router with a rotary axis");
    assert_eq!(
        now["axes"][3],
        json!({
            "kind": "rotary", "name": "A", "dir": [-1.0, 0.0, 0.0], "pivot": [0.0, 150.0, -60.0],
            "range": "continuous", "max_feed": 7200.0, "max_accel": 1440.0
        })
    );
    assert_eq!(now["kinematics"]["part_side"], json!(["A"]));

    // Its range limited: the switch off shows the two angles.
    f.click("A turns without limit");
    f.type_into("A range from (deg)", "-90");
    f.type_into("A range to (deg)", "90");
    f.click(APPLY_INLINE);
    assert_eq!(
        f.inline()["axes"][3]["range"],
        json!({ "min": -90.0, "max": 90.0 })
    );

    // Taken away: out of the axes and out of the chain, with the apply.
    f.click(&remove);
    assert_eq!(f.inline()["axes"].as_array().unwrap().len(), 4);
    f.click(APPLY_INLINE);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let now = f.inline();
    assert_eq!(now["axes"], before["axes"]);
    assert_eq!(now["kinematics"], before["kinematics"]);
}

/// A machine that is not the user's is not changed in place: applying it under its own id is
/// refused at the id; *Duplicate machine* starts a machine of the user's own, which is.
#[test]
fn a_built_in_machine_is_duplicated_not_changed() {
    let mut f = Fixture::new();
    f.click(OPEN);
    // The window opens on the job's machine.
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-grbl-300x300")
    );
    f.type_into("Highest cut feed (mm/min)", "3500");
    let problems = f.shell().machine_window_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "/id");
    assert!(
        problems[0].1.contains("not yours to change"),
        "{problems:?}"
    );
    f.click(APPLY);
    assert!(f.settings.store.borrow().is_empty());
    let lines = f.shell().problem_lines();
    assert!(
        lines.iter().any(|l| l.contains("machine_not_saved")),
        "{lines:?}"
    );
    f.click(RESET);
    assert!(!f.shell().machine_edits_unapplied());

    f.click(DUPLICATE);
    assert_eq!(f.shell().machine_window_shown(), None);
    assert!(f.shell().machine_edits_unapplied() || f.h.query_by_label(APPLY).is_some());
    f.type_into("Highest cut feed (mm/min)", "3500");
    f.click(APPLY);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let m = f
        .stored("machines/generic-grbl-300x300-2.json")
        .expect("the copy is stored");
    assert_eq!(m.id, "generic-grbl-300x300-2");
    assert_eq!(m.feeds.max_cut, 3500.0);
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-grbl-300x300-2")
    );

    // The user's own machine is applied in place, to the same file.
    f.type_into("Highest cut feed (mm/min)", "3600");
    assert!(f.shell().machine_window_problems().is_empty());
    f.click(APPLY);
    assert_eq!(f.settings.store.borrow().len(), 1);
    assert_eq!(
        f.stored("machines/generic-grbl-300x300-2.json")
            .unwrap()
            .feeds
            .max_cut,
        3600.0
    );
}

/// Nothing typed is dropped unseen: while the window's machine has edits that are not
/// applied, no other machine is shown, the window stays open and PathCraft stays open.
#[test]
fn unapplied_edits_hold_the_window_and_the_close() {
    let mut f = Fixture::new();
    f.click(OPEN);
    f.type_into("Machine name", "Renamed");
    assert!(f.shell().machine_edits_unapplied());
    // The other rows and the window's buttons wait.
    f.click(&format!("{ROW}generic-linuxcnc-400x300"));
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-grbl-300x300")
    );
    f.click(CLOSE);
    assert!(f.shell().machine_window().is_some());
    // PathCraft's close is held, with a message.
    if let Some(v) = f.h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
        v.events.push(egui::ViewportEvent::Close);
    }
    f.h.run_steps(2);
    let lines = f.shell().problem_lines();
    assert!(
        lines.iter().any(|l| l.contains("machine_edits_open")),
        "{lines:?}"
    );
    // Reset frees it.
    f.click(RESET);
    assert!(!f.shell().machine_edits_unapplied());
    f.click(&format!("{ROW}generic-linuxcnc-400x300"));
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-linuxcnc-400x300")
    );
    f.click(CLOSE);
    assert!(f.shell().machine_window().is_none());
}

/// *Save machine to library* stores the job's own machine under its id once that is its own;
/// a job on a library machine that changes is calculated again.
#[test]
fn the_jobs_machine_is_saved_to_the_library_and_a_changed_machine_recalculates() {
    let mut f = Fixture::new();
    f.click(EDIT_IN_JOB);
    // Under a built-in machine's id it is refused.
    f.click(SAVE_TO_LIBRARY);
    assert!(f.settings.store.borrow().is_empty());
    let lines = f.shell().problem_lines();
    assert!(
        lines.iter().any(|l| l.contains("machine_not_saved")),
        "{lines:?}"
    );
    // Under an id of its own it is stored, with the arc tolerance GRBL needs stated.
    f.type_into("Machine id", "shop-router");
    f.type_into("Arc tolerance (mm)", "0.002");
    f.click(APPLY_INLINE);
    let from = f.shell().log().len();
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(
        f.ran(from),
        ["machine.check", "machine.add", "machine.list"]
    );
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    assert_eq!(
        f.stored("machines/shop-router.json").unwrap().id,
        "shop-router"
    );
    // The job keeps its own; the library's is chosen like any other.
    assert_eq!(f.inline()["id"], "shop-router");
    f.choose("Machine", "shop-router");
    f.click(CALCULATE_ALL);
    assert_eq!(
        f.shell().verdict("top"),
        Some(crate::findings::Verdict::Passed)
    );

    // The library's machine changed: the job's program was for the machine as it was.
    f.click(MACHINE);
    f.click(OPEN);
    assert_eq!(f.shell().machine_window_shown(), Some("shop-router"));
    f.type_into("Highest cut feed (mm/min)", "500");
    f.click(APPLY);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    assert_eq!(f.shell().verdict("top"), None);
    assert_eq!(
        f.shell().program_state("top"),
        crate::job_tree::ProgramState::NotCalculated
    );
}

/// Without a settings store a machine cannot be kept, and the window says so; a store that
/// fails is an error and the library is as it was.
#[test]
fn a_store_that_cannot_be_written_is_an_error() {
    let mut f = Fixture::new();
    *f.settings.fail.borrow_mut() = Some("disk full".to_owned());
    f.click(OPEN);
    f.click(DUPLICATE);
    let from = f.shell().log().len();
    f.click(APPLY);
    assert_eq!(f.ran(from), ["machine.check"]);
    let lines = f.shell().problem_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("machine_not_saved") && l.contains("disk full")),
        "{lines:?}"
    );
    assert_eq!(f.shell().ws.machines.len(), 2);
    assert!(f.settings.store.borrow().is_empty());
    // The new machine is still in the form.
    let w = f.shell().machine_window().unwrap();
    assert!(w.editing.as_ref().is_some_and(|e| e.id.is_none()));
}

/// The field table reads every machine of the repository's library and writes it back
/// unchanged, and has a field for every value of it: nothing of a machine file is out of the
/// editor's reach but its format id, its axes' kinds and letters (the axis buttons') and the
/// empty `overrides`.
#[test]
fn the_fields_cover_every_library_machine_and_write_it_back_unchanged() {
    fn leaves(v: &Value, at: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(m) if !m.is_empty() => {
                for (k, v) in m {
                    leaves(v, &format!("{at}/{k}"), out);
                }
            }
            Value::Array(a) if a.iter().any(|v| v.is_object() || v.is_array()) => {
                for (i, v) in a.iter().enumerate() {
                    leaves(v, &format!("{at}/{i}"), out);
                }
            }
            _ => out.push(at.to_owned()),
        }
    }
    let mut seen = 0;
    for text in MACHINES {
        let machine: Value = serde_json::from_str(text).unwrap();
        let id = machine["id"].as_str().unwrap();
        let fields = machine_fields(&machine, &dialects());
        let mut form = Form::load(&fields, &machine);
        assert!(!form.changed(), "{id}");
        // As a file has it, and as the engine hands it out: the same machine, and the latter
        // to the letter (no value is written that was not there, none in another form).
        let built = form.build(&fields).expect("every field reads");
        assert_eq!(normal(&built), normal(&machine), "{id}");
        let handed = normal(&machine);
        let mut form = Form::load(&machine_fields(&handed, &dialects()), &handed);
        assert_eq!(
            form.build(&machine_fields(&handed, &dialects())).as_ref(),
            Some(&handed),
            "{id}"
        );
        let mut all = Vec::new();
        leaves(&machine, "", &mut all);
        for leaf in all {
            let not_a_field = ["/schema", "/$schema", "/controller/overrides"]
                .contains(&leaf.as_str())
                || (leaf.starts_with("/axes/")
                    && (leaf.ends_with("/kind") || leaf.ends_with("/name")));
            let owned = form.field_key(&leaf).is_some_and(|k| {
                k.trim_end_matches('#').starts_with(&leaf)
                    || leaf.starts_with(k.trim_end_matches('#'))
            });
            assert!(owned || not_a_field, "{id}: no field for {leaf}");
            seen += 1;
        }
    }
    assert!(seen > 300, "{seen} values");
}

/// Shown in inches, a machine is written back to the value: its travel, feeds, pivot and work
/// offsets are lengths the form converts, and one left alone keeps its exact value.
#[test]
fn a_machine_shown_in_inches_is_written_back_unchanged() {
    use crate::units::Units;
    for text in [MACHINES[0], MACHINES[7]] {
        let machine = normal(&serde_json::from_str::<Value>(text).unwrap());
        let fields = machine_fields(&machine, &dialects());
        let mut form = Form::load_in(&fields, &machine, Units::Inch);
        // 300 mm of travel reads 11.811 in; degrees and rpm are not lengths.
        if machine["id"] == "generic-grbl-300x300" {
            assert_eq!(form.values["/axes/0/max"], "11.811");
            assert_eq!(form.values["/spindle/max_rpm"], "24000");
        }
        assert_eq!(form.build(&fields).as_ref(), Some(&machine));
        // A length typed in inches is written in mm.
        form.values.insert("/axes/0/max".into(), "20".into());
        let built = form.build(&fields).expect("every field reads");
        assert_eq!(built["axes"][0]["max"], json!(508.0));
    }
}

/// The table's conventions, as the job's editors keep them: every field says what it is (a
/// one-line hint) and has a tooltip, every number names its unit (the S value has none), and
/// no two fields share a label, however many axes there are.
#[test]
fn every_field_has_a_hint_a_tooltip_a_unit_and_a_label_of_its_own() {
    use crate::form::Kind;
    let mut machine: Value = serde_json::from_str(MACHINES[7]).unwrap();
    machine = with_rotary(&machine, "B").unwrap();
    machine["axes"][4]["range"] = json!({ "min": -90, "max": 90 });
    let fields = machine_fields(&machine, &dialects());
    let mut labels = std::collections::BTreeSet::new();
    let mut problems = Vec::new();
    let mut count = 0;
    crate::form::walk(&fields, false, &mut |f, _| {
        if matches!(f.kind, Kind::Section { .. }) {
            return;
        }
        count += 1;
        if !labels.insert(f.label.clone()) {
            problems.push(format!("{}: a label used twice", f.label));
        }
        match f.hint.as_deref() {
            Some(h) if !h.is_empty() && !h.contains('\n') && h.len() <= 100 => {}
            other => problems.push(format!("{}: hint {other:?}", f.label)),
        }
        if f.tooltip.as_deref().is_none_or(str::is_empty) {
            problems.push(format!("{}: no tooltip", f.label));
        }
        for text in [&f.hint, &f.tooltip].into_iter().flatten() {
            if text.contains("  ") {
                problems.push(format!("{}: a run of spaces in {text:?}", f.label));
            }
        }
        let unit = crate::theme::split_unit(&f.label).1;
        let no_unit = f.hint.as_deref().is_some_and(|h| h.contains("no unit"));
        match &f.kind {
            Kind::Num { .. } if unit.is_none() && f.label != "Full-power S value" => {
                problems.push(format!("{}: no unit", f.label));
            }
            Kind::Nums { .. } if unit.is_none() && !no_unit => {
                problems.push(format!("{}: no unit", f.label));
            }
            _ => {}
        }
    });
    assert!(count > 60, "{count} fields");
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(
        fields
            .last()
            .is_some_and(|f| matches!(f.kind, Kind::Section { advanced: true, .. })),
        "Advanced comes last"
    );
}

/// The axis helpers on values that are no machine: no change, never a panic.
#[test]
fn the_axis_helpers_take_anything() {
    for junk in [
        json!(null),
        json!(3),
        json!([]),
        json!({}),
        json!({ "axes": 7 }),
    ] {
        assert_eq!(with_rotary(&junk, "A"), None, "{junk}");
        assert_eq!(without_axis(&junk, "A"), None, "{junk}");
        assert_eq!(rotary_axes(&junk), Vec::<String>::new());
        assert_eq!(free_rotary_letters(&junk), ["A", "B", "C"]);
        // A form over it loads and builds.
        let fields = machine_fields(&junk, &dialects());
        let mut form = Form::load(&fields, &junk);
        let _ = form.build_all(&fields);
    }
    let blank = blank_machine();
    assert_eq!(free_rotary_letters(&blank), ["A", "B", "C"]);
    let with = with_rotary(&blank, "B").unwrap();
    assert_eq!(rotary_axes(&with), ["B"]);
    assert_eq!(free_rotary_letters(&with), ["A", "C"]);
    assert_eq!(with["kinematics"]["part_side"], json!(["B"]));
    assert_eq!(without_axis(&with, "B"), Some(blank.clone()));
    assert_eq!(without_axis(&blank, "B"), None);
    // A machine without a chain gets one for its new axis.
    let bare = json!({ "axes": [] });
    assert_eq!(
        with_rotary(&bare, "A").unwrap()["kinematics"],
        json!({ "part_side": ["A"] })
    );
}

/// Review of #258: a machine given the id of another of the user's own machines is refused at
/// its id, when the field is left and at the apply, from *Duplicate* and *New machine* alike;
/// *Save machine to library* asks before it replaces one. The other machine's file is as it
/// was.
#[test]
fn a_machine_is_never_replaced_by_one_given_its_id() {
    let mut f = Fixture::new();
    f.click(OPEN);
    f.click(NEW);
    fill_router(&mut f, "my-router");
    f.click(APPLY);
    let first = f.stored("machines/my-router.json").expect("stored");
    assert_eq!(first.spindle.max_rpm, 24000.0);

    // A second machine of the user's own, then given the first one's id.
    f.click(DUPLICATE);
    f.type_into("Machine id", "other");
    f.type_into("X travel to (mm)", "9000");
    f.type_into("Highest speed (rpm)", "60000");
    f.click(APPLY);
    assert!(f.stored("machines/other.json").is_some());
    assert_eq!(f.shell().machine_window_shown(), Some("other"));
    f.type_into("Machine id", "my-router");
    let problems = f.shell().machine_window_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "/id");
    assert!(problems[0].1.contains("already"), "{problems:?}");
    let from = f.shell().log().len();
    f.click(APPLY);
    assert!(!f.ran(from).contains(&"machine.add".to_owned()));
    let lines = f.shell().problem_lines();
    assert!(
        lines.iter().any(|l| l.contains("machine_not_saved")),
        "{lines:?}"
    );
    assert_eq!(f.stored("machines/my-router.json"), Some(first.clone()));
    assert_eq!(
        f.stored("machines/other.json").unwrap().spindle.max_rpm,
        60000.0
    );
    assert_eq!(f.settings.store.borrow().len(), 2);
    f.click(RESET);

    // A new machine under an id that is taken.
    f.click(NEW);
    fill_router(&mut f, "my-router");
    f.type_into("Highest speed (rpm)", "30000");
    f.click(APPLY);
    assert_eq!(f.stored("machines/my-router.json"), Some(first.clone()));
    assert_eq!(f.shell().machine_window_problems()[0].0, "/id");
    f.click(RESET);
    f.click(CLOSE);

    // The job's own machine under an id that is taken: nothing is stored before the prompt
    // is answered, and its Keep stores nothing.
    f.click(EDIT_IN_JOB);
    f.type_into("Machine id", "my-router");
    f.type_into("Highest cut feed (mm/min)", "1234");
    f.click(APPLY_INLINE);
    assert_eq!(f.inline()["id"], "my-router");
    let from = f.shell().log().len();
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.ran(from), [GET]);
    assert_eq!(
        f.shell().machine_replace_prompt().map(|r| r.id.as_str()),
        Some("my-router")
    );
    assert_eq!(f.stored("machines/my-router.json"), Some(first.clone()));
    f.click(KEEP_LIBRARY);
    assert_eq!(f.stored("machines/my-router.json"), Some(first.clone()));

    // The user's own machine shown is still applied in place.
    f.click(OPEN);
    f.click(&format!("{ROW}my-router"));
    f.type_into("Highest speed (rpm)", "20000");
    assert!(f.shell().machine_window_problems().is_empty());
    f.click(APPLY);
    assert_eq!(
        f.stored("machines/my-router.json").unwrap().spindle.max_rpm,
        20000.0
    );
}

/// Review of #258: the axis buttons keep what was typed, a text that does not read as its
/// value and a required field cleared too, each with its mark; in the window and in the
/// inspector.
#[test]
fn the_axis_buttons_keep_what_was_typed() {
    let add = format!("{ADD_ROTARY}A");
    let remove = format!("{REMOVE_AXIS}A");
    // The window.
    let mut f = Fixture::new();
    f.click(OPEN);
    f.type_into("X travel to (mm)", "25O");
    f.type_into("Highest speed (rpm)", "");
    f.type_into("Machine name", "Typed");
    let marks = f.shell().machine_window_problems();
    assert_eq!(marks.len(), 2, "{marks:?}");
    let value = |f: &Fixture, key: &str| {
        let w = f.shell().machine_window().unwrap();
        w.editing.as_ref().unwrap().form.values[key].clone()
    };
    f.click(&add);
    assert_eq!(value(&f, "/axes/0/max"), "25O");
    assert_eq!(value(&f, "/spindle/max_rpm"), "");
    assert_eq!(value(&f, "/name"), "Typed");
    assert_eq!(value(&f, "/kinematics/part_side"), "A");
    assert_eq!(f.shell().machine_window_problems(), marks);
    assert!(f.h.query_by_label("A pivot (mm) x").is_some());
    // The new axis's own fields typed, then the axis taken away: the rest stays.
    f.type_into("A highest feed (deg/min)", "720O");
    f.click(&remove);
    assert_eq!(value(&f, "/axes/0/max"), "25O");
    assert_eq!(value(&f, "/spindle/max_rpm"), "");
    assert_eq!(value(&f, "/kinematics/part_side"), "");
    assert!(f.h.query_by_label("A pivot (mm) x").is_none());
    assert_eq!(f.shell().machine_window_problems(), marks);
    // Nothing of it was stored.
    assert!(f.settings.store.borrow().is_empty());

    // The inspector.
    let mut f = Fixture::new();
    f.click(EDIT_IN_JOB);
    f.type_into("X travel to (mm)", "25O");
    f.type_into("Highest speed (rpm)", "");
    f.click(&add);
    let form = &f.shell().ws.forms[INLINE_KEY];
    assert_eq!(form.values["/axes/0/max"], "25O");
    assert_eq!(form.values["/spindle/max_rpm"], "");
    assert!(form.errors.contains_key("/axes/0/max"));
    f.h.run();
    assert!(f.marks() >= 1);
}

/// Review of #258: an axis taken away from between others moves the later axes' texts up.
#[test]
fn keys_follow_an_axis_taken_away() {
    assert_eq!(
        key_after("/axes/2/max", None).as_deref(),
        Some("/axes/2/max")
    );
    assert_eq!(
        key_after("/axes/2/max", Some(3)).as_deref(),
        Some("/axes/2/max")
    );
    assert_eq!(key_after("/axes/3/max", Some(3)), None);
    assert_eq!(key_after("/axes/3/range#", Some(3)), None);
    assert_eq!(
        key_after("/axes/4/dir/0", Some(3)).as_deref(),
        Some("/axes/3/dir/0")
    );
    assert_eq!(
        key_after("/axes/4/range#", Some(3)).as_deref(),
        Some("/axes/3/range#")
    );
    assert_eq!(
        key_after("/spindle/max_rpm", Some(0)).as_deref(),
        Some("/spindle/max_rpm")
    );
    assert_eq!(
        key_after("/axes/x/max", Some(0)).as_deref(),
        Some("/axes/x/max")
    );
    // Two rotary axes, the first taken away with something typed into the second.
    let mut machine: Value = serde_json::from_str(MACHINES[7]).unwrap();
    machine = normal(&machine);
    let mut two = with_rotary(&machine, "B").unwrap();
    two["axes"][4] = json!({
        "kind": "rotary", "name": "B", "dir": [0.0, 1.0, 0.0], "pivot": [1.0, 2.0, 3.0],
        "range": { "min": -90.0, "max": 90.0 }, "max_feed": 3600.0, "max_accel": 720.0
    });
    let mut form = Form::load(&machine_fields(&two, &dialects()), &two);
    form.values.insert("/axes/4/max_feed".into(), "36OO".into());
    form.values.insert("/axes/4/range/max".into(), "45".into());
    let (next, new) = restructured(
        &form,
        &two,
        &two,
        &dialects(),
        crate::units::Units::Mm,
        &AxisAsk::Remove("A".to_owned()),
    )
    .unwrap();
    assert_eq!(rotary_axes(&next), ["B"]);
    assert_eq!(new.values["/axes/3/max_feed"], "36OO");
    assert_eq!(new.values["/axes/3/range/max"], "45");
    assert_eq!(new.values["/axes/3/range#"], "false");
    assert_eq!(new.values["/kinematics/part_side"], "B");
    assert!(!new.values.contains_key("/axes/4/max_feed"));
}

/// Review of #258: the arc tolerance is the controller's setting in mm, far finer than the
/// inches a form shows, and stays in mm in both display units.
#[test]
fn the_arc_tolerance_stays_in_mm() {
    use crate::units::Units;
    let mut machine = normal(&serde_json::from_str::<Value>(MACHINES[0]).unwrap());
    machine["controller"]["arc_tolerance_mm"] = json!(0.001);
    let fields = machine_fields(&machine, &dialects());
    let mut form = Form::load_in(&fields, &machine, Units::Inch);
    assert_eq!(form.values["/controller/arc_tolerance_mm"], "0.001");
    assert_eq!(form.build(&fields).as_ref(), Some(&machine));
    form.values
        .insert("/controller/arc_tolerance_mm".into(), "0.002".into());
    let built = form.build(&fields).unwrap();
    assert_eq!(built["controller"]["arc_tolerance_mm"], json!(0.002));
    let mut labels = Vec::new();
    crate::form::walk(
        &crate::units::localise(&fields, Units::Inch),
        false,
        &mut |f, _| {
            labels.push(f.label.clone());
        },
    );
    assert!(labels.contains(&"Arc tolerance (mm)".to_owned()));
    assert!(labels.contains(&"X travel to (in)".to_owned()));
}

/// *Remove machine* takes a machine of the user's own out of the library after its prompt:
/// the file is set aside, never deleted, and the session forgets the machine. A machine that
/// is not the user's, and one the open job is on, cannot be removed.
#[test]
fn a_user_machine_is_removed_after_a_prompt_and_its_file_set_aside() {
    let mut f = Fixture::new();
    f.click(OPEN);
    // A built-in machine is not the user's to remove.
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-grbl-300x300")
    );
    let why =
        f.h.state_mut()
            .machine_remove_blocked("generic-grbl-300x300")
            .unwrap_err();
    assert!(why.contains("Not yours"), "{why}");
    f.h.state_mut().ask_remove_machine("generic-grbl-300x300");
    assert_eq!(f.shell().machine_remove_prompt(), None);

    f.click(NEW);
    fill_router(&mut f, "my-router");
    f.click(APPLY);
    let stored = f
        .settings
        .store
        .borrow()
        .get("machines/my-router.json")
        .cloned();
    assert!(stored.is_some());

    // The prompt's Keep changes nothing and runs nothing.
    let from = f.shell().log().len();
    f.click(REMOVE);
    assert_eq!(f.shell().machine_remove_prompt(), Some("my-router"));
    f.click(KEEP);
    assert_eq!(f.shell().machine_remove_prompt(), None);
    assert_eq!(f.ran(from), Vec::<String>::new());
    assert!(
        f.settings
            .store
            .borrow()
            .contains_key("machines/my-router.json")
    );

    // The open job on it: not removed, and the button says why.
    f.click(CLOSE);
    f.choose("Machine", "my-router");
    f.click(OPEN);
    let why =
        f.h.state_mut()
            .machine_remove_blocked("my-router")
            .unwrap_err();
    assert!(
        why.contains("The open job is on machine my-router"),
        "{why}"
    );
    f.h.state_mut().ask_remove_machine("my-router");
    assert_eq!(f.shell().machine_remove_prompt(), None);
    f.click(CLOSE);
    f.choose("Machine", "generic-grbl-300x300");

    // Removed: the file is set aside with its bytes, the library and the session forget it.
    f.click(OPEN);
    f.click(&format!("{ROW}my-router"));
    let from = f.shell().log().len();
    f.click(REMOVE);
    f.click(CONFIRM_REMOVE);
    assert_eq!(f.ran(from), [REMOVE_COMMAND, "machine.list"]);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    {
        let store = f.settings.store.borrow();
        assert!(!store.contains_key("machines/my-router.json"));
        assert_eq!(
            store.get("machines/my-router.json.removed").cloned(),
            stored
        );
        assert_eq!(store.len(), 1);
    }
    assert!(f.shell().ws.machines.iter().all(|m| m["id"] != "my-router"));
    assert_eq!(f.shell().machine_window_shown(), None);
    assert!(f.h.query_by_label(&format!("{ROW}my-router")).is_none());
    let gone = f.h.state_mut().call(GET, json!({ "id": "my-router" }));
    assert!(gone.is_err());

    // Made and removed again: the next free name, the first copy untouched.
    f.click(NEW);
    fill_router(&mut f, "my-router");
    f.type_into("Highest speed (rpm)", "20000");
    f.click(APPLY);
    f.click(REMOVE);
    f.click(CONFIRM_REMOVE);
    let store = f.settings.store.borrow();
    assert_eq!(
        store.get("machines/my-router.json.removed").cloned(),
        stored
    );
    assert!(store.contains_key("machines/my-router.json.removed.1"));
    assert_eq!(store.len(), 2);
}

/// A machine definition of the repository's library under another id.
fn machine_as(id: &str) -> Value {
    let mut m: Value = serde_json::from_str(MACHINES[0]).expect("a machine file");
    m["id"] = json!(id);
    m
}

/// The job's machine edited in the job and given `id`, then *Save machine to library*.
fn save_inline_as(f: &mut Fixture, id: &str) {
    f.click(EDIT_IN_JOB);
    f.type_into("Machine id", id);
    f.click(APPLY_INLINE);
    f.click(SAVE_TO_LIBRARY);
}

/// A machine is the user's own only when the session has it from the user's file. Here the
/// store holds `machines/shop.json`, but the session's `shop` came from the start directory,
/// which hides it: the hidden file is neither set aside nor written over, and there is no
/// replace prompt.
#[test]
fn a_machine_of_the_start_directory_is_not_the_users_whatever_the_store_holds() {
    let mut f = Fixture::new();
    let hidden = machine_as("shop").to_string().into_bytes();
    f.settings
        .store
        .borrow_mut()
        .insert("machines/shop.json".to_owned(), hidden.clone());
    f.h.state_mut().machines.files = None;
    let mut started = machine_as("shop");
    started["name"] = json!("The start directory's");
    let from_start = crate::abs!("/start/shop.json");
    let r = f.h.state_mut().call(
        "machine.add",
        json!({ "machine": started, "source": from_start }),
    );
    assert!(r.is_ok(), "{r:?}");
    f.h.state_mut().reload_machines();
    f.click(OPEN);
    f.click(&format!("{ROW}shop"));
    assert!(f.h.state_mut().own_machines().is_empty());

    let why = f.h.state_mut().machine_remove_blocked("shop").unwrap_err();
    assert!(why.contains("Not yours to remove"), "{why}");
    let from = f.shell().log().len();
    f.h.state_mut().ask_remove_machine("shop");
    assert_eq!(f.shell().machine_remove_prompt(), None);
    // An answer without a prompt removes nothing either.
    f.h.state_mut().machines.removing = Some("shop".to_owned());
    f.h.state_mut().answer_remove(true);
    assert_eq!(f.ran(from), Vec::<String>::new());
    f.click(CLOSE);

    // Saved from a job under that id: refused as a machine of another file, never asked.
    let from = f.shell().log().len();
    save_inline_as(&mut f, "shop");
    assert_eq!(f.shell().machine_replace_prompt(), None);
    assert!(!f.ran(from).iter().any(|c| c == "machine.add"));
    let lines = f.shell().problem_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("machine_not_saved") && l.contains(from_start)),
        "{lines:?}"
    );
    let store = f.settings.store.borrow();
    assert_eq!(store.get("machines/shop.json"), Some(&hidden));
    assert_eq!(store.len(), 1);
    let shop = f.shell().ws.machines.iter().find(|m| m["id"] == "shop");
    assert_eq!(shop.map(|m| &m["source"]), Some(&json!(from_start)));
}

/// The library names a user machine's file with the separators of the front end that read it
/// (on Windows `…\\pathcraft\\machines/shop.json`, and a doubled one after a folder given with a
/// trailing separator): it is the user's own all the same, and another folder's is not.
#[test]
fn a_user_machine_is_the_users_however_its_source_is_separated() {
    assert!(same_file(
        r"C:\Users\u\AppData\Roaming\pathcraft\machines/shop.json",
        r"C:\Users\u\AppData\Roaming\pathcraft/machines/shop.json",
    ));
    assert!(same_file(
        "/cfg//machines/shop.json",
        "/cfg/machines/shop.json"
    ));
    assert!(!same_file(
        "/cfg/machines/shop.json",
        "/start/machines/shop.json"
    ));
    assert!(!same_file(
        "/cfg/machines/shop.json",
        "/cfg/machines/shop2.json"
    ));
    assert!(!same_file("/cfg/machines/shop.json", "machines/shop.json"));
    assert!(!same_file(
        "/cfg/machines/shop.json",
        "cfg/machines/shop.json"
    ));

    for folder in [
        format!("{}\\machines", crate::harness::MEM_SETTINGS_FOLDER),
        format!("{}//machines", crate::harness::MEM_SETTINGS_FOLDER),
    ] {
        let mut f = Fixture::new();
        let text = machine_as("shop").to_string().into_bytes();
        f.settings
            .store
            .borrow_mut()
            .insert("machines/shop.json".to_owned(), text);
        f.h.state_mut().machines.files = None;
        let r = f.h.state_mut().call(
            "machine.add",
            json!({ "machine": machine_as("shop"), "source": format!("{folder}/shop.json") }),
        );
        assert!(r.is_ok(), "{r:?}");
        f.h.state_mut().reload_machines();
        let own = f.h.state_mut().own_machines();
        assert_eq!(
            own.get("shop").map(String::as_str),
            Some("machines/shop.json"),
            "{folder}"
        );
        assert_eq!(f.h.state_mut().machine_remove_blocked("shop"), Ok(()));
    }
}

/// A file of the store that the library did not take (here no valid machine) does not make
/// the built-in machine whose id it carries the user's own: its bytes stay as they are.
#[test]
fn a_rejected_file_with_a_built_in_id_makes_nothing_the_users() {
    let mut f = Fixture::new();
    let rejected = br#"{"id":"generic-grbl-300x300","travel":"none"}"#.to_vec();
    f.settings
        .store
        .borrow_mut()
        .insert("machines/mine.json".to_owned(), rejected.clone());
    f.h.state_mut().machines.files = None;
    f.click(OPEN);
    assert!(f.h.state_mut().own_machines().is_empty());
    let why =
        f.h.state_mut()
            .machine_remove_blocked("generic-grbl-300x300")
            .unwrap_err();
    assert!(why.contains("Not yours to remove"), "{why}");
    f.h.state_mut().ask_remove_machine("generic-grbl-300x300");
    assert_eq!(f.shell().machine_remove_prompt(), None);
    f.click(CLOSE);

    // The job's machine, changed, saved under the built-in id: no prompt, nothing written.
    f.click(EDIT_IN_JOB);
    f.type_into("Machine name", "Mine now");
    f.click(APPLY_INLINE);
    let from = f.shell().log().len();
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.shell().machine_replace_prompt(), None);
    assert!(!f.ran(from).iter().any(|c| c == "machine.add"));
    let lines = f.shell().problem_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("machine_not_saved") && l.contains("not yours to change")),
        "{lines:?}"
    );
    let store = f.settings.store.borrow();
    assert_eq!(store.get("machines/mine.json"), Some(&rejected));
    assert_eq!(store.len(), 1);
}

/// The remove prompt of a machine that hides another of its id says, before anything is
/// removed, that the hidden one returns at the next start and jobs are calculated on it.
#[test]
fn the_remove_prompt_names_a_machine_that_returns() {
    let mut f = Fixture::new();
    let below = "builtin:machines/shop.json";
    let r = f.h.state_mut().call(
        "machine.add",
        json!({ "machine": machine_as("shop"), "source": below }),
    );
    assert!(r.is_ok(), "{r:?}");
    f.h.state_mut().reload_machines();
    // The user's own over it, made in the window.
    f.click(OPEN);
    f.click(&format!("{ROW}shop"));
    f.click(DUPLICATE);
    f.type_into("Machine id", "shop-2");
    f.click(APPLY);
    assert_eq!(f.shell().machine_hides("shop-2"), Vec::<String>::new());
    f.click(REMOVE);
    assert_eq!(
        f.h.query_all_by_label_contains("returns when PathCraft next starts")
            .count(),
        0
    );
    f.click(KEEP);

    // A machine of the user's own that hides the one of `below`.
    let mine = format!("{}/machines/shop.json", crate::harness::MEM_SETTINGS_FOLDER);
    let text = machine_as("shop").to_string().into_bytes();
    f.settings
        .store
        .borrow_mut()
        .insert("machines/shop.json".to_owned(), text);
    f.h.state_mut().machines.files = None;
    let r = f.h.state_mut().call(
        "machine.add",
        json!({ "machine": machine_as("shop"), "source": mine }),
    );
    assert!(r.is_ok(), "{r:?}");
    f.h.state_mut().reload_machines();
    f.h.run();
    assert_eq!(f.shell().machine_hides("shop"), [below]);
    f.click(&format!("{ROW}shop"));
    f.click(REMOVE);
    assert_eq!(f.shell().machine_remove_prompt(), Some("shop"));
    for words in [
        below,
        "returns when PathCraft next starts",
        "calculated again, on it",
    ] {
        assert!(
            f.h.query_all_by_label_contains(words).count() > 0,
            "{words}"
        );
    }
    f.click(CONFIRM_REMOVE);
    let lines: Vec<String> = f
        .shell()
        .messages()
        .all()
        .map(crate::Message::line)
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("machine_removed") && l.contains(below)),
        "{lines:?}"
    );
}

/// A store that cannot rename leaves the machine where it was, in the library and the session.
#[test]
fn a_removal_that_cannot_be_written_removes_nothing() {
    let mut f = Fixture::new();
    f.click(OPEN);
    f.click(DUPLICATE);
    f.click(APPLY);
    assert_eq!(
        f.shell().machine_window_shown(),
        Some("generic-grbl-300x300-2")
    );
    *f.settings.fail.borrow_mut() = Some("read-only".to_owned());
    let from = f.shell().log().len();
    f.click(REMOVE);
    f.click(CONFIRM_REMOVE);
    assert_eq!(f.ran(from), Vec::<String>::new());
    let lines = f.shell().problem_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("machine_not_saved") && l.contains("read-only")),
        "{lines:?}"
    );
    assert!(
        f.settings
            .store
            .borrow()
            .contains_key("machines/generic-grbl-300x300-2.json")
    );
    assert!(
        f.shell()
            .ws
            .machines
            .iter()
            .any(|m| m["id"] == "generic-grbl-300x300-2")
    );
}

/// *Save machine to library* over a machine of the user's own asks first: the prompt names
/// the machine and the fields that would change; *Keep library machine* changes nothing,
/// *Replace library machine* stores the job's machine. A machine that is not the user's is
/// refused without a prompt, as before.
#[test]
fn saving_over_a_user_machine_asks_and_names_what_changes() {
    let mut f = Fixture::new();
    f.click(EDIT_IN_JOB);
    // Under a built-in machine's id: refused, no prompt.
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.shell().machine_replace_prompt(), None);
    assert!(f.settings.store.borrow().is_empty());
    // Under an id of its own: stored at once, nothing to replace.
    f.type_into("Machine id", "shop-router");
    f.type_into("Arc tolerance (mm)", "0.002");
    f.click(APPLY_INLINE);
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.shell().machine_replace_prompt(), None);
    let first = f.stored("machines/shop-router.json").expect("stored");
    // Saved again unchanged: nothing to do, no prompt.
    let from = f.shell().log().len();
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.ran(from), [GET]);
    assert_eq!(f.shell().machine_replace_prompt(), None);

    // The job's machine changed, and given a rotary axis: the prompt names both.
    f.type_into("Highest cut feed (mm/min)", "1234");
    f.type_into("Machine name", "Shop router");
    f.click(&format!("{ADD_ROTARY}A"));
    for (label, text) in [
        ("A highest feed (deg/min)", "7200"),
        ("A acceleration (deg/s²)", "1440"),
        ("A pivot (mm) x", "0"),
        ("A pivot (mm) y", "150"),
        ("A pivot (mm) z", "-40"),
        ("A direction x", "-1"),
        ("A direction y", "0"),
        ("A direction z", "0"),
    ] {
        f.type_into(label, text);
    }
    f.click(APPLY_INLINE);
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let from = f.shell().log().len();
    f.click(SAVE_TO_LIBRARY);
    assert_eq!(f.ran(from), [GET]);
    let prompt = f
        .shell()
        .machine_replace_prompt()
        .expect("the prompt")
        .clone();
    assert_eq!(prompt.id, "shop-router");
    assert_eq!(prompt.changes[0], "axis A (added)");
    for label in [
        "Machine name",
        "Highest cut feed (mm/min)",
        "A pivot (mm)",
        "Axes that move the part",
    ] {
        assert!(
            prompt.changes.iter().any(|c| c == label),
            "{label}: {:?}",
            prompt.changes
        );
    }
    assert!(!prompt.changes.iter().any(|c| c == "Highest speed (rpm)"));
    // Shown to the user.
    assert!(
        f.h.query_all_by_label_contains("Replace machine shop-router in your library?")
            .count()
            > 0
    );
    assert!(f.h.query_all_by_label_contains("Highest cut feed").count() > 0);

    // Keep: nothing stored.
    let from = f.shell().log().len();
    f.click(KEEP_LIBRARY);
    assert_eq!(f.ran(from), Vec::<String>::new());
    assert_eq!(f.stored("machines/shop-router.json"), Some(first.clone()));
    // Replace: the job's machine is the library's.
    f.click(SAVE_TO_LIBRARY);
    let from = f.shell().log().len();
    f.click(REPLACE);
    assert_eq!(
        f.ran(from),
        ["machine.check", "machine.add", "machine.list"]
    );
    assert_eq!(f.shell().problem_lines(), Vec::<String>::new());
    let now = f.stored("machines/shop-router.json").expect("stored");
    assert_eq!(now.feeds.max_cut, 1234.0);
    assert_eq!(now.name, "Shop router");
    assert_eq!(now.axes.len(), 4);
    assert_eq!(f.settings.store.borrow().len(), 1);
    assert_eq!(f.shell().machine_replace_prompt(), None);
}

/// What a replace prompt names: the fields that differ by their labels, in form order, and the
/// axes the two machines do not share; nothing for the same machine.
#[test]
fn the_changes_of_a_replacement_are_named_by_field() {
    let units = crate::units::Units::Mm;
    let old = normal(&serde_json::from_str::<Value>(MACHINES[7]).unwrap());
    assert_eq!(
        changes(&old, &old, &dialects(), units),
        Vec::<String>::new()
    );
    let mut new = old.clone();
    new["spindle"]["max_rpm"] = json!(18000.0);
    new["axes"][0]["max"] = json!(450.0);
    assert_eq!(
        changes(&old, &new, &dialects(), units),
        ["Highest speed (rpm)", "X travel to (mm)"]
    );
    let without = without_axis(&old, "A").unwrap();
    let named = changes(&old, &without, &dialects(), units);
    assert_eq!(named[0], "axis A (removed)");
    assert!(
        named.contains(&"Axes that move the part".to_owned()),
        "{named:?}"
    );
    // Values that are no machines name nothing and do not panic.
    for junk in [json!(null), json!([]), json!({ "axes": 3 })] {
        let _ = changes(&junk, &old, &dialects(), units);
        let _ = changes(&old, &junk, &dialects(), units);
    }
}
