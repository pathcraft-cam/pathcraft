//! UI tests of M2.3: the ribbon, the left panel, the editors and Calculate, driven through the
//! headless harness by label, the way a user drives them.

use crate::Dispatch;
use crate::OpStatus;
use crate::Selection;
use crate::Shell;
use crate::form::Absent;
use crate::form::Field;
use crate::form::Form;
use crate::form::Kind;
use crate::form::Variant;
use crate::form::json_patch;
use crate::form::merge_diff;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::messages::Message;
use serde_json::Value;
use serde_json::json;

const POCKET_JOB: &str = include_str!("../../../corpus/07-pocket-rect/job.json");
const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

/// A tall window, so the long editors need little scrolling.
fn ui(shell: Shell) -> Harness<'static, Shell> {
    harness_sized(shell, TALL)
}

fn files() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

/// Replaces the text of the field labelled `label`, as a user selecting it all and typing.
fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

/// Opens the combo box labelled `label` and picks `option`.
fn choose(h: &mut Harness<'_, Shell>, label: &str, option: &str) {
    Script::new(h).choose(label, option);
}

/// The commands the shell ran but the reads and the checks on leaving a field (M2b.20).
fn ids(shell: &Shell) -> Vec<&str> {
    let on_leave = shell.checks_on_leave();
    shell
        .log()
        .iter()
        .enumerate()
        .filter(|(i, _)| !on_leave.contains(i))
        .map(|(_, r)| r.id.as_str())
        .filter(|id| !crate::actions::READS.contains(id))
        .collect()
}

/// The corpus pocket job as the engine reads it, with the part at `PART_PATH` and without what
/// the editors do not edit (`$schema`, notes).
fn expected_pocket_job() -> Value {
    let mut job: Value = serde_json::from_str(POCKET_JOB).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    job["meta"].as_object_mut().unwrap().remove("notes");
    job["parts"][0]["source"]["path"] = json!(PART_PATH);
    let mut d = EngineDispatch::with_library(files());
    d.invoke("job.open", json!({ "job": job })).unwrap();
    d.invoke("job.get", json!({})).unwrap()["value"]["job"].clone()
}

/// Builds the M1 pocket job (corpus 07) from nothing through the ribbon, the tool library,
/// the part, setup and operation editors (`harness::build_pocket_job`, which the scripted
/// UI tests of M2.8 share).
fn build_pocket_job(h: &mut Harness<'_, Shell>) {
    crate::harness::build_pocket_job(&mut Script::new(h), PART_PATH).unwrap();
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
}

/// The pocket job built through the editors is the corpus job, every action was one registry
/// command, and replaying the logged commands gives the same job: no action is UI-only.
#[test]
fn the_editors_build_the_same_job_as_the_commands() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    let got = h.state().job().cloned().unwrap();
    let corpus = expected_pocket_job();
    assert_eq!(got, corpus);
    assert_eq!(
        ids(h.state()),
        [
            "command.list",
            "machine.list",
            "tools.load",
            "job.new",
            // Each editor checks the job its edit would leave before it sends the edit: the
            // job's name (M2c.9), the tool.
            "job.validate",
            "job.edit",
            "job.validate",
            "job.edit",
            "part.import",
            "job.edit",
            "job.validate",
            "job.edit",
            "job.validate",
            "job.edit",
            "job.validate",
            "op.add"
        ]
    );
    assert!(h.state().log().iter().all(|r| r.error.is_none()));

    // The same commands, typed into the CLI (or MCP), give the same job.
    let mut d = EngineDispatch::with_library(files());
    for r in h.state().log() {
        d.invoke(&r.id, r.params.clone()).unwrap();
    }
    let replayed = d.invoke("job.get", json!({})).unwrap()["value"]["job"].clone();
    assert_eq!(replayed, corpus);
}

/// Calculate generates, posts and verifies; an edit marks the operation out of date, and an
/// undo back to the calculated job makes it verified again.
#[test]
fn calculate_marks_operations_and_edits_make_them_out_of_date() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::OutOfDate));
    // The job tree's row shows the status (its accessibility value is the row's text).
    let row = |h: &Harness<'_, Shell>| h.get_by_label("Operation pocket").value();
    assert!(row(&h).unwrap().ends_with(", out of date"), "{:?}", row(&h));
    h.get_by_label("Job status: 1 of 1 operations out of date · unsaved");

    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().op_status("pocket"),
        Some(OpStatus::Verified),
        "{:?}",
        h.state().problem_lines()
    );
    // The calculation, then the 3D view reloading what it generated.
    let ids: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids[ids.len() - 2..], ["job.run", "view.scene"]);
    assert!(row(&h).unwrap().ends_with(", verified"), "{:?}", row(&h));
    h.get_by_label(
        "Job status: all 1 operations up to date · last result: the program passed · unsaved",
    );
    let run = h.state().calculation("top").unwrap().as_ref().unwrap();
    assert_eq!(run["files"].as_array().unwrap().len(), 1);

    // An edit through the operation editor: one op.update, the operation is out of date.
    type_into(&mut h, "Step down (mm)", "1");
    click(&mut h, "Apply operation");
    let last = h
        .state()
        .log()
        .iter()
        .rfind(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .unwrap();
    assert_eq!(last.id, "op.update");
    assert_eq!(
        last.params,
        json!({ "id": "pocket", "changes": { "heights": { "step_down": 1.0 } } })
    );
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::OutOfDate));

    // A change to the setup makes it out of date too; undo returns to the calculated job.
    click(&mut h, "Job");
    click(&mut h, "Undo");
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::Verified));
    click(&mut h, "Redo");
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::OutOfDate));
    click(&mut h, "Undo");
    click(&mut h, "Clearance of top");
    type_into(&mut h, "Safe Z (mm)", "30");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::OutOfDate));

    // A switched-off operation is not calculated (M2d.4, M2g.2: its In program switch).
    click(&mut h, "Switch off operation pocket");
    assert_eq!(h.state().op_status("pocket"), Some(OpStatus::Disabled));
    assert!(
        h.get_by_label("Calculate all")
            .accesskit_node()
            .is_disabled()
    );
}

/// A failed calculation is shown, with the oracle's findings, and the operation says so.
#[test]
fn a_failed_calculation_is_shown() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    // The drawing is 4 mm deep into a 15 mm stock; a bottom below the stock cannot be cut.
    type_into(&mut h, "Bottom (mm)", "-40");
    click(&mut h, "Apply operation");
    click(&mut h, "Calculate all");
    let status = h.state().op_status("pocket").unwrap();
    assert!(matches!(status, OpStatus::Failed(_)), "{status:?}");
    let m = h.state().messages().current()[0].clone();
    assert_eq!(m.severity, pathcraft_engine::Severity::Error, "{m:?}");
    assert_eq!(m.scope, crate::messages::Scope::Calc("top".into()));
    // The job status and the Verify tab's heading name the setup in the same words, and so
    // does the message.
    h.get_by_label_contains("Verification: not verified (");
    h.get_by_label_contains(
        "Job status: 1 of 1 operations failed · last result: the program not verified (",
    );
    click(&mut h, "Messages");
    h.get_by_label("· calculation");
    // The code and the message as reported are in the folded details (M2b.11).
    assert!(
        h.query_by_label_contains(&format!("{}: ", m.code))
            .is_none()
    );
    crate::harness::open_message_details(&mut h);
    h.get_by_label_contains(&format!("{}: ", m.code));
}

/// Bad input in an editor field is an error beside the field, and nothing is sent.
#[test]
fn bad_field_input_is_shown_and_nothing_is_sent() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    click(&mut h, "Add tool");
    let before = h.state().log().len();
    // Each field left before the next is clicked: the problem it shows moves the rows under it.
    for (label, text) in [
        ("Cutter diameter (mm)", "abc"),
        ("Flute length (mm)", "inf"),
        ("Shank diameter (mm)", "NaN"),
        ("Stickout (mm)", "1e400"),
        ("Flutes", "-2"),
        ("Tool number (T)", "99999999999"),
    ] {
        let mut s = Script::new(&mut h);
        s.type_into(label, text);
        s.leave();
    }
    click(&mut h, "Add the tool");
    assert_eq!(h.state().log().len(), before, "nothing was sent");
    assert_eq!(h.state().job().unwrap()["tools"], json!([]));
    h.get_by_label("⚠ not a number: abc");
    h.get_by_label("⚠ not a finite number: inf");
    h.get_by_label("⚠ not a finite number: NaN");
    h.get_by_label("⚠ not a finite number: 1e400");
    h.get_by_label("⚠ not a whole number ≥ 0: -2");
    h.get_by_label("⚠ not a whole number ≥ 0: 99999999999");
    assert_eq!(
        h.get_all_by_label("⚠ required").count(),
        2,
        "name, gauge length"
    );
    // One summary of the apply in the Messages tab (E6 of the UI review), and under it one
    // message per field, each pointing at its field: an empty required one as "Required: …".
    let all = h.state().messages().current().to_vec();
    let [summary, fields @ ..] = all.as_slice() else {
        panic!("{all:?}");
    };
    assert_eq!(summary.code, crate::messages::code::FIELDS_TO_FIX);
    assert_eq!(
        summary.text,
        "2 required fields are empty (Tool name, Gauge length (mm)) and 6 do not read as \
         their values (Tool number (T), Cutter diameter (mm), Flute length (mm), Shank diameter \
         (mm), Stickout (mm), Flutes); nothing was sent"
    );
    assert_eq!(fields.len(), 8, "{fields:?}");
    assert!(fields.iter().all(|m| {
        m.part_of == Some(summary.seq)
            && m.field
                .as_ref()
                .is_some_and(|(editor, _)| editor == "new-tool")
    }));
    let required: Vec<String> = fields
        .iter()
        .filter(|m| m.code == crate::messages::code::REQUIRED_FIELD)
        .map(Message::headline)
        .collect();
    assert_eq!(
        required,
        ["Required: Tool name", "Required: Gauge length (mm)"]
    );
    assert_eq!(
        fields
            .iter()
            .filter(|m| m.code == crate::messages::code::INVALID_FIELD)
            .count(),
        6
    );
    click(&mut h, "Messages");
    h.get_by_label("Fields to fill in or correct");
    h.get_by_label("Required: Tool name");
    h.get_by_label(
        "Cutter diameter (mm): not a number: abc; nothing was sent (see the marked field).",
    );
    crate::harness::open_message_details(&mut h);
    h.get_by_label(
        "invalid_field: Cutter diameter (mm): not a number: abc; nothing was sent (see the \
         marked field)",
    );
}

/// The tool library edits every cutter kind: a ball end mill added, made a bull-nose with a
/// corner radius, a corner radius of half the diameter refused at its field, and back to flat.
#[test]
fn the_tool_library_edits_ball_and_bull_nose_cutters() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    click(&mut h, "Add tool");
    for (label, text) in [
        ("Tool name", "ball6"),
        ("Tool description", "6 mm ball"),
        ("Flute length (mm)", "20"),
        ("Shank diameter (mm)", "6"),
        ("Stickout (mm)", "30"),
        ("Gauge length (mm)", "70"),
        ("Flutes", "2"),
    ] {
        type_into(&mut h, label, text);
    }
    choose(&mut h, "Cutter", "Ball end mill");
    // The bull-nose's corner radius is not a field of a ball.
    assert!(h.query_by_label("Corner radius (mm)").is_none());
    type_into(&mut h, "Cutter diameter (mm)", "6");
    click(&mut h, "Add the tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    let cutter =
        |h: &Harness<'_, Shell>| h.state().job().unwrap()["tools"][0]["tool"]["cutter"].clone();
    assert_eq!(cutter(&h), json!({ "kind": "ball", "d": 6.0 }));

    // The added tool is selected; it becomes a bull-nose, keeping its diameter.
    choose(&mut h, "Cutter", "Bull-nose end mill");
    assert_eq!(
        h.get_by_label("Cutter diameter (mm)").value().as_deref(),
        Some("6")
    );
    type_into(&mut h, "Corner radius (mm)", "1");
    click(&mut h, "Apply tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(cutter(&h), json!({ "kind": "bull", "d": 6.0, "r": 1.0 }));
    assert_eq!(*ids(h.state()).last().unwrap(), "job.edit");

    // Half the diameter is a ball: the validator marks the field, nothing is sent and the job
    // is unchanged.
    type_into(&mut h, "Corner radius (mm)", "3");
    click(&mut h, "Apply tool");
    let m = h.state().problem_lines();
    assert!(m[0].starts_with("invalid_job: "), "{m:?}");
    assert!(
        m.iter()
            .any(|l| l.contains("ball end mill") && l.contains("/tools/0/tool/cutter/r")),
        "{m:?}"
    );
    h.get_by_label_contains("⚠ 3 is not below half the diameter, 3");
    assert_eq!(*ids(h.state()).last().unwrap(), "job.validate");
    assert_eq!(cutter(&h), json!({ "kind": "bull", "d": 6.0, "r": 1.0 }));

    // Back to flat: the corner radius goes with the kind.
    choose(&mut h, "Cutter", "Flat end mill");
    click(&mut h, "Apply tool");
    assert_eq!(cutter(&h), json!({ "kind": "flat", "d": 6.0 }));
}

/// The tool editor edits the cone kinds (M5.1): a V-bit added with its included angle and tip,
/// the body diameter kept across kinds, an engraver's tip flat, an angle of 180 refused at its
/// field, and back to a flat end mill without the cone's fields.
#[test]
fn the_tool_editor_edits_the_cone_kinds() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    click(&mut h, "Add tool");
    for (label, text) in [
        ("Tool name", "v90"),
        ("Tool description", "90° V-bit"),
        ("Flute length (mm)", "5"),
        ("Shank diameter (mm)", "6.35"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        type_into(&mut h, label, text);
    }
    choose(&mut h, "Cutter", "V-bit");
    assert!(h.query_by_label("Corner radius (mm)").is_none());
    assert!(h.query_by_label("Tip flat (mm)").is_none());
    type_into(&mut h, "Cutter diameter (mm)", "6.35");
    type_into(&mut h, "Included angle (deg)", "90");
    type_into(&mut h, "Tip diameter (mm)", "0.1");
    click(&mut h, "Add the tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    let cutter =
        |h: &Harness<'_, Shell>| h.state().job().unwrap()["tools"][0]["tool"]["cutter"].clone();
    assert_eq!(
        cutter(&h),
        json!({ "kind": "vbit", "d": 6.35, "angle": 90.0, "tip_d": 0.1 })
    );

    // An engraver: the diameter and angle stay, the tip is its flat.
    choose(&mut h, "Cutter", "Engraver");
    assert_eq!(
        h.get_by_label("Cutter diameter (mm)").value().as_deref(),
        Some("6.35")
    );
    assert_eq!(
        h.get_by_label("Included angle (deg)").value().as_deref(),
        Some("90")
    );
    assert!(h.query_by_label("Tip diameter (mm)").is_none());
    type_into(&mut h, "Included angle (deg)", "30");
    type_into(&mut h, "Tip flat (mm)", "0.2");
    click(&mut h, "Apply tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(
        cutter(&h),
        json!({ "kind": "engraver", "d": 6.35, "angle": 30.0, "tip_flat": 0.2 })
    );

    // A chamfer mill: the tip diameter is a field of its own, empty.
    choose(&mut h, "Cutter", "Chamfer mill");
    type_into(&mut h, "Included angle (deg)", "90");
    type_into(&mut h, "Tip diameter (mm)", "1");
    click(&mut h, "Apply tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(
        cutter(&h),
        json!({ "kind": "chamfer", "d": 6.35, "angle": 90.0, "tip_d": 1.0 })
    );

    // 180 degrees is no cone: the validator marks the field and the job is unchanged.
    type_into(&mut h, "Included angle (deg)", "180");
    click(&mut h, "Apply tool");
    let m = h.state().problem_lines();
    assert!(
        m.iter().any(|l| l.contains("/tools/0/tool/cutter/angle")),
        "{m:?}"
    );
    h.get_by_label_contains("⚠ must be the included angle in degrees, above 0 and below 180");
    assert_eq!(
        cutter(&h),
        json!({ "kind": "chamfer", "d": 6.35, "angle": 90.0, "tip_d": 1.0 })
    );

    // Back to flat: the cone's fields go with the kind.
    choose(&mut h, "Cutter", "Flat end mill");
    click(&mut h, "Apply tool");
    assert_eq!(cutter(&h), json!({ "kind": "flat", "d": 6.35 }));
}

/// What the job's validator rejects is marked beside its field before anything is sent, a
/// problem outside the editor is listed with where it is, and the job is unchanged.
#[test]
fn a_rejected_edit_is_shown_with_its_location() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    let before = h.state().job().cloned();
    let sent = |h: &Harness<'_, Shell>| -> usize {
        let edits = ["job.edit", "op.update", "op.add"];
        h.state()
            .log()
            .iter()
            .filter(|r| edits.contains(&r.id.as_str()))
            .count()
    };
    let edits = sent(&h);
    // A stock with a size below 0: the validator finds its max below its min, which the
    // field says as its size (M2c.3).
    click(&mut h, "Stock of top");
    type_into(&mut h, "Stock size (mm) z", "-5");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(h.state().job().cloned(), before);
    assert_eq!(sent(&h), edits, "nothing was sent");
    let m = h.state().problem_lines();
    assert!(
        m[0].starts_with("invalid_job: The job's validator found 1 problem; nothing was sent"),
        "{m:?}"
    );
    assert!(
        m.iter().any(|l| l.contains("(at job /setups/0/stock")),
        "{m:?}"
    );
    h.get_by_label("⚠ must be above 0 mm");
    click(&mut h, "Messages");
    // The root cause first, the summary folded into its details (M2b.11).
    h.get_by_label("Value out of range");
    assert!(h.query_by_label("Problem in the job").is_none());
    crate::harness::open_message_details(&mut h);
    h.get_by_label_contains("invalid_job: The job's validator found 1 problem; nothing was sent");
    // The user's input stays in the field to be corrected.
    assert_eq!(
        h.get_by_label("Stock size (mm) z").value().as_deref(),
        Some("-5")
    );
    click(&mut h, "Clear messages");
    assert!(h.state().problem_lines().is_empty());
    // Cleared messages stay listed under Earlier.
    assert!(!h.state().messages().earlier().is_empty());
    type_into(&mut h, "Stock size (mm) z", "15");

    // A tool renamed to a Name that is no id: marked beside the field, nothing sent.
    click(&mut h, "Tool flat6");
    type_into(&mut h, "Tool name", "flat 7");
    click(&mut h, "Apply tool");
    assert_eq!(h.state().job().cloned(), before);
    assert_eq!(sent(&h), edits, "nothing was sent");
    h.get_by_label("⚠ `flat 7` is not an id (1 to 64 of A-Z a-z 0-9 - _ .)");
}

/// The machine's node shows the machine's axes and dialect, and changing it is one
/// `job.edit`.
#[test]
fn the_machine_node_shows_and_changes_the_machine() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    assert_eq!(
        h.get_by_label(crate::job_tree::MACHINE).value().as_deref(),
        Some("Machine, generic-grbl-300x300")
    );
    click(&mut h, crate::job_tree::MACHINE);
    h.get_by_label("Axes: X (linear), Y (linear), Z (linear)");
    h.get_by_label("Controller dialect: grbl-1.1");
    // The heads it carries (M2m.15).
    h.get_by_label("Heads: spindle");
    choose(&mut h, "Machine", "generic-linuxcnc-400x300");
    let job = h.state().job().unwrap();
    assert_eq!(
        job["machine"],
        json!({ "ref": { "id": "generic-linuxcnc-400x300" } })
    );
    h.get_by_label_contains("Controller dialect: linuxcnc");
    let last = h
        .state()
        .log()
        .iter()
        .rfind(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .unwrap();
    assert_eq!(last.id, "job.edit");
}

/// Operations move, and are removed, in the job tree (M2c.7: the ribbon has no buttons for
/// it); each is one command.
#[test]
fn operations_are_ordered_and_removed_in_the_job_tree() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    // A second operation: a facing pass, moved in front with Alt+Up.
    click(&mut h, "Add facing");
    for (label, text) in [
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1200"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Add the operation");
    // Named by its kind (M2l.7).
    assert_eq!(h.state().selection(), &Selection::Op("facing".into()));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowUp);
    h.run();
    let order = |h: &Harness<'_, Shell>| -> Vec<String> {
        h.state().job().unwrap()["setups"][0]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(order(&h), ["facing", "pocket"]);
    click(&mut h, "Remove operation facing");
    assert_eq!(order(&h), ["pocket"]);
    assert_eq!(h.state().selection(), &Selection::None);
    let tail: Vec<&str> = ids(h.state()).into_iter().rev().take(3).collect();
    assert_eq!(tail, ["op.remove", "op.move", "op.add"]);
}

/// Opening a job that does not exist, or saving over unsaved edits, is an error shown under the
/// ribbon, never a panic; Save as writes the job and clears `unsaved`.
#[test]
fn file_actions_report_their_errors() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "Messages");
    crate::harness::pick_file(&mut h, "Open…", crate::abs!("/w/missing.pcjob.json"));
    h.get_by_label("File cannot be opened or saved");
    crate::harness::open_message_details(&mut h);
    h.get_by_label_contains(&format!(
        "io: cannot read {}/w/missing.pcjob.json",
        crate::harness::DRIVE
    ));
    click(&mut h, "New job");
    click(&mut h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut h), "s", [10, 10, 10]);
    click(&mut h, crate::editors::ADD_PROPERTIES);
    // Another new job over unsaved edits asks first (M2b.14); Cancel keeps the job.
    click(&mut h, "New job");
    assert_eq!(
        h.state().unsaved_prompt(),
        Some(&crate::basics::Replace::NewJob)
    );
    click(&mut h, crate::basics::CANCEL);
    assert_eq!(h.state().unsaved_prompt(), None);
    assert_eq!(h.state().setups.len(), 1);
    crate::harness::pick_file(&mut h, "Save as…", crate::abs!("/w/out.pcjob.json"));
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    h.get_by_label("Job status: no operations");
    click(&mut h, "New job");
    assert_eq!(h.state().setups.len(), 0, "{:?}", h.state().problem_lines());
    // A new job is unsaved too, so opening over it asks; Don't save opens the file.
    crate::harness::pick_file(&mut h, "Open…", crate::abs!("/w/out.pcjob.json"));
    assert_eq!(h.state().setups.len(), 0);
    click(&mut h, crate::basics::DONT_SAVE);
    assert_eq!(h.state().setups, ["top"], "{:?}", h.state().problem_lines());
}

/// The job tree chooses the active setup (D56): there is no other setup selector.
#[test]
fn the_job_tree_picks_the_active_setup() {
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    // The first is the job's properties, named `top` (M2c.10); the second asks its name.
    for (id, add) in [
        ("top", crate::editors::ADD_PROPERTIES),
        ("second", "Add the setup"),
    ] {
        click(&mut h, "Add setup");
        crate::harness::fill_new_setup(&mut Script::new(&mut h), id, [10, 10, 10]);
        click(&mut h, add);
    }
    // The setup added last is the active one; selecting another setup's node in the job
    // tree makes it active (D56: the tree is the setup selector).
    assert_eq!(h.state().selected_setup(), Some("second"));
    assert!(h.state().tree_row("Setup second").unwrap().active);
    click(&mut h, "Setup top");
    assert_eq!(h.state().selected_setup(), Some("top"));
    assert!(h.state().tree_row("Setup top").unwrap().active);
    assert!(!h.state().tree_row("Setup second").unwrap().active);
    // Its stock's node, its program's, too.
    click(&mut h, "Program of second");
    assert_eq!(h.state().selected_setup(), Some("second"));
    click(&mut h, "Stock of top");
    assert_eq!(h.state().selected_setup(), Some("top"));
    click(&mut h, "Setup top");
    click(&mut h, "Remove setup top");
    assert_eq!(h.state().setups, ["second"]);
    assert_eq!(h.state().selected_setup(), Some("second"));
}

/// Profile and drill editors write every field they show; a rotary setup the engine refuses
/// (here: an axis the machine lacks) is the engine's error, shown, not hidden by the UI.
#[test]
fn profile_drill_and_rotary_values_go_through_the_engine() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    click(&mut h, "Add profile");
    for (label, text) in [
        ("Operation name", "outline"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1000"),
        ("Plunge feed (mm/min)", "300"),
        ("Bottom (mm)", "-15"),
    ] {
        type_into(&mut h, label, text);
    }
    choose(&mut h, "Side", "Inside");
    click(&mut h, "Tabs");
    type_into(&mut h, "Tabs per curve", "4");
    type_into(&mut h, "Tab width (mm)", "5");
    type_into(&mut h, "Tab height (mm)", "1.5");
    click(&mut h, "Advanced operation fields");
    choose(&mut h, "Direction", "Climb");
    choose(&mut h, "Lead-in", "Arc");
    type_into(&mut h, "Lead-in radius (mm)", "2");
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][1];
    assert_eq!(op["id"], "outline", "{:?}", h.state().problem_lines());
    assert_eq!(
        op["kind"],
        json!({ "profile": { "side": "inside", "direction": "climb",
                             "tabs": { "count": 4, "width": 5.0, "height": 1.5 } } })
    );
    assert_eq!(op["linking"]["lead_in"], json!({ "arc": { "r": 2.0 } }));

    click(&mut h, "Add drill");
    for (label, text) in [
        ("Operation name", "holes"),
        ("Spindle (rpm)", "18000"),
        ("Plunge feed (mm/min)", "200"),
        ("Bottom (mm)", "-15"),
    ] {
        type_into(&mut h, label, text);
    }
    // A drill has no cut feed of its own (M2l.7), and its hole diameters are in the main
    // section.
    assert!(h.query_by_label("Cut feed (mm/min)").is_none());
    type_into(&mut h, "Hole diameters (mm) min", "3");
    type_into(&mut h, "Hole diameters (mm) max", "8");
    choose(&mut h, "Cycle", "Peck (G83)");
    type_into(&mut h, "Peck depth (mm)", "2");
    // Its contours are chosen in the 3D view (M2d.1, `geometry_mode_tests`); the drawing's
    // one contour is all of it, the default.
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][2];
    assert_eq!(op["id"], "holes", "{:?}", h.state().problem_lines());
    assert_eq!(
        op["kind"],
        json!({ "drill": { "cycle": { "peck": { "depth": 2.0 } }, "diameters": [3.0, 8.0] } })
    );
    assert_eq!(op["geometry"]["select"], "all");
    // Created in the editor, it validates with its cut feed the plunge feed (M2l.7).
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 18000.0, "cut": 200.0, "plunge": 200.0 })
    );
    // Editing the plunge feed writes the cut feed too.
    type_into(&mut h, "Plunge feed (mm/min)", "250");
    click(&mut h, "Apply operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][2];
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 18000.0, "cut": 250.0, "plunge": 250.0 })
    );

    // Rotary workholding is in the format (golden rule 7) but not machinable in v1.
    let before = h.state().job().cloned();
    click(&mut h, "Workholding of top");
    choose(&mut h, "Workholding", "On a rotary axis");
    type_into(&mut h, "Rotary joint", "A");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(h.state().job().cloned(), before);
    let m = h.state().problem_lines();
    // The 3-axis machine has no axis A (a rotary setup validates since M6.3).
    assert!(
        m.iter().any(|l| l.contains("the machine has no axis A")),
        "{m:?}"
    );
}

/// The Toolpaths tab adds an engraving (M5.3): its editor shows what an engraving has (a
/// bottom, a step down that defaults to one pass, a plunge or ramp entry) and not what the
/// strategy refuses for it (a top, allowances, leads), and the operation it adds is an
/// `engrave`.
#[test]
fn an_engraving_is_added_from_the_ribbon() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    click(&mut h, "Add engraving");
    // Under the Tool: what sets the line's width.
    h.get_by_label_contains(crate::editors::ENGRAVE_WIDTH_NOTE);
    for (label, text) in [
        ("Operation name", "lettering"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "600"),
        ("Plunge feed (mm/min)", "150"),
        ("Bottom (mm)", "-0.3"),
    ] {
        type_into(&mut h, label, text);
    }
    if h.query_by_label("Retract").is_none() {
        click(&mut h, "Advanced operation fields");
    }
    assert!(h.query_by_label("Step down (mm)").is_some());
    for absent in [
        // Cut into the stock top: another top is unsupported.
        "Top (mm)",
        "Allowance XY (mm)",
        "Allowance Z (mm)",
        "Lead-in",
        "Lead-out",
        "Lead feed (mm/min)",
    ] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    choose(&mut h, "Entry", "Ramp");
    type_into(&mut h, "Ramp angle (deg)", "10");
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][1];
    assert_eq!(op["id"], "lettering", "{:?}", h.state().problem_lines());
    assert_eq!(op["kind"], json!({ "engrave": {} }));
    assert_eq!(op["heights"], json!({ "bottom": -0.3 }));
    assert_eq!(op["linking"]["entry"], json!({ "ramp": { "angle": 10.0 } }));
    assert!(h.state().tree_row("Operation lettering").is_some());
}

/// The Toolpaths tab adds a thread milling operation (M5.45): its editor shows the thread's
/// size, side and hand, a required bottom and a top, the passes, direction and the circles'
/// range, and none of what the validator refuses for a thread (a step down, allowances, an
/// entry, leads, ramp and lead feeds); the operation it adds is a `thread` with the thread
/// mill, and a thread the tool cannot cut is the validator's error, shown at its field.
#[test]
fn a_thread_milling_operation_is_added_from_the_ribbon() {
    let mut h = ui(shell_with(files()));
    let mut job = expected_pocket_job();
    job["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "tm6", "tool": {
        "number": 2, "name": "M6 thread mill",
        "cutter": { "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125,
                    "teeth": 1, "neck_d": 3.4, "neck_len": 12 },
        "flute_length": 1, "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 3,
        "center_cutting": false } }));
    let opened = h.state_mut().edit("job.open", json!({ "job": job }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    click(&mut h, "Toolpaths");
    click(&mut h, "Add thread milling");
    choose(&mut h, "Tool", "tm6");
    for (label, text) in [
        ("Operation name", "m6"),
        ("Spindle (rpm)", "12000"),
        ("Cut feed (mm/min)", "300"),
        ("Plunge feed (mm/min)", "150"),
        ("Major diameter (mm)", "6"),
        ("Pitch (mm)", "1"),
        ("Bottom (mm)", "-10"),
    ] {
        type_into(&mut h, label, text);
    }
    choose(&mut h, "Side", "Internal (a tapped hole)");
    choose(&mut h, "Hand", "Left-hand");
    if h.query_by_label("Retract").is_none() {
        click(&mut h, "Advanced operation fields");
    }
    for shown in [
        "Top (mm)",
        "Passes",
        "Direction",
        "Hole diameters (mm) min",
        "Retract",
    ] {
        assert!(h.query_by_label(shown).is_some(), "{shown}");
    }
    for absent in [
        "Step down (mm)",
        "Allowance XY (mm)",
        "Allowance Z (mm)",
        "Entry",
        "Lead-in",
        "Lead-out",
        "Ramp feed (mm/min)",
        "Lead feed (mm/min)",
    ] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    type_into(&mut h, "Passes", "2");
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][1];
    assert_eq!(op["id"], "m6", "{:?}", h.state().problem_lines());
    assert_eq!(op["tool"], "tm6");
    assert_eq!(
        op["kind"],
        json!({ "thread": { "major_d": 6.0, "pitch": 1.0, "side": "internal", "hand": "left",
                            "direction": "climb", "passes": 2 } })
    );
    assert_eq!(op["heights"], json!({ "bottom": -10.0 }));
    assert!(h.state().tree_row("Operation m6").is_some());

    // A pitch at the major diameter is the validator's error, at its field: nothing is sent
    // and the job is unchanged.
    let before = h.state().job().cloned();
    type_into(&mut h, "Pitch (mm)", "6");
    click(&mut h, "Apply operation");
    let m = h.state().problem_lines();
    assert!(m.iter().any(|l| l.contains("/kind/thread/pitch")), "{m:?}");
    assert_eq!(h.state().job().cloned(), before);
}

/// The Toolpaths tab adds a laser line (M5.13) to a job with a laser on a machine with one: its
/// editor chooses among the job's lasers and shows the power, the passes and the focus step,
/// the burn and focus feeds and the focus height, and none of a cutter's fields (a spindle
/// speed, a bottom, a step down, an entry, leads); the operation it adds burns with the laser,
/// with `rpm` 0.
#[test]
fn a_laser_line_is_added_from_the_ribbon() {
    let mut h = ui(shell_with(files()));
    let mut job = expected_pocket_job();
    job["machine"] = json!({ "inline": serde_json::from_str::<Value>(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap() });
    job["lasers"] = json!([{ "id": "diode",
        "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }]);
    job["setups"][0]["operations"] = json!([]);
    let opened = h.state_mut().edit("job.open", json!({ "job": job }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    click(&mut h, "Toolpaths");
    click(&mut h, "Add laser line");
    for (label, text) in [
        ("Operation name", "outline"),
        ("Power (× full)", "0.9"),
        ("Passes", "3"),
        ("Focus step (mm)", "1"),
        ("Burn feed (mm/min)", "300"),
        ("Focus feed (mm/min)", "300"),
    ] {
        type_into(&mut h, label, text);
    }
    if h.query_by_label("Focus height (mm)").is_none() {
        click(&mut h, "Advanced operation fields");
    }
    assert!(h.query_by_label("Focus height (mm)").is_some());
    for absent in [
        "Spindle (rpm)",
        "Bottom (mm)",
        "Step down (mm)",
        "Entry",
        "Lead-in",
        "Retract",
    ] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][0];
    assert_eq!(op["id"], "outline", "{:?}", h.state().problem_lines());
    assert_eq!(op["tool"], "diode");
    assert_eq!(
        op["kind"],
        json!({ "laser_line": { "power": 0.9, "passes": 3, "focus_step": 1.0 } })
    );
    assert_eq!(op["feeds"]["rpm"].as_f64(), Some(0.0));
    assert!(h.state().tree_row("Operation outline").is_some());
}

// --- Forms without a window ---------------------------------------------------------------

fn entry_field() -> Vec<Field> {
    vec![
        Field::new(
            "Entry",
            "/entry",
            Kind::Variant {
                absent: Absent::First,
                variants: vec![
                    Variant::unit("plunge"),
                    Variant::with(
                        "helix",
                        vec![Field::req("r", "/r"), Field::req("a", "/angle")],
                    ),
                ],
            },
        ),
        Field::num("Step", "/step"),
        Field::new(
            "Lead",
            "/lead",
            Kind::Variant {
                absent: Absent::Omit,
                variants: vec![Variant::with("arc", vec![Field::req("lr", "/r")])],
            },
        ),
    ]
}

#[test]
fn a_form_reads_back_what_it_loaded() {
    let fields = entry_field();
    let v = json!({ "entry": { "helix": { "r": 2.0, "angle": 3.5 } }, "step": -1.25, "keep": [1] });
    let mut f = Form::load(&fields, &v);
    assert_eq!(f.values["/entry#"], "helix");
    assert_eq!(f.values["/entry/helix/angle"], "3.5");
    assert_eq!(f.values["/lead#"], "");
    assert_eq!(f.build(&fields), Some(v.clone()));

    // Switching variants writes the new one; emptying an optional number removes it.
    f.values.insert("/entry#".into(), "plunge".into());
    f.values.insert("/step".into(), " ".into());
    f.values.insert("/lead#".into(), "arc".into());
    f.values.insert("/lead/arc/r".into(), "4".into());
    let built = f.build(&fields).unwrap();
    assert_eq!(
        built,
        json!({ "entry": "plunge", "lead": { "arc": { "r": 4.0 } }, "keep": [1] })
    );
    assert_eq!(
        merge_diff(&v, &built),
        Some(json!({ "entry": "plunge", "step": null, "lead": { "arc": { "r": 4.0 } } }))
    );
    assert_eq!(merge_diff(&v, &v), None);
}

/// A variant the editor does not offer (a job file's `faces` in a drawing's Selection) is
/// shown as it is and written back unchanged, never dropped (M2d.1: the editors offer only what
/// they can choose).
#[test]
fn a_variant_the_editor_does_not_offer_is_kept() {
    let fields = vec![Field::new(
        "Selection",
        "/select",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![Variant::unit("all")],
        },
    )];
    let v = json!({ "select": { "faces": [3] } });
    let mut f = Form::load(&fields, &v);
    assert_eq!(f.values["/select#"], "faces");
    assert_eq!(f.build(&fields), Some(v));
    // Absent, the first variant is the default and is written.
    let mut f = Form::load(&fields, &json!({}));
    assert_eq!(f.build(&fields), Some(json!({ "select": "all" })));
}

/// M2h.11: a value kept with a variant (the file an operation's faces count in) is never
/// shown, is written beside the value while its variant is chosen, goes when another variant
/// is chosen, and is reset with the variant's field, so it never describes another list than
/// the one it came with.
#[test]
fn a_kept_value_goes_with_its_variant() {
    let fields = vec![Field::new(
        "Selection",
        "/geometry/select",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![
                Variant::unit("all"),
                Variant::with(
                    "faces",
                    vec![
                        Field::new(
                            "Faces",
                            "",
                            Kind::IntList {
                                first: 1,
                                one: "face",
                                many: "faces",
                            },
                        ),
                        Field::new(
                            "",
                            "#file",
                            Kind::Kept {
                                at: "/geometry/faces_sha256",
                            },
                        ),
                    ],
                ),
            ],
        },
    )];
    let v = json!({ "geometry": { "select": { "faces": [0, 4] }, "faces_sha256": "aa" } });
    let mut f = Form::load(&fields, &v);
    assert_eq!(f.values["/geometry/select/faces"], "1, 5");
    assert_eq!(f.values["/geometry/select/faces#file"], "aa");
    assert_eq!(f.build(&fields), Some(v.clone()));
    assert!(!f.changed());
    // Faces chosen again, in another file: both are written.
    f.values.insert("/geometry/select/faces".into(), "2".into());
    f.values
        .insert("/geometry/select/faces#file".into(), "bb".into());
    assert_eq!(
        f.build(&fields),
        Some(json!({ "geometry": { "select": { "faces": [1] }, "faces_sha256": "bb" } }))
    );
    // The Selection's reset brings the list back with its own file, not the new one.
    f.reset_field(&fields[0], "/geometry/select");
    assert_eq!(f.build(&fields), Some(v.clone()));
    // All of the part: the file goes with the faces.
    f.values.insert("/geometry/select#".into(), "all".into());
    assert_eq!(
        f.build(&fields),
        Some(json!({ "geometry": { "select": "all" } }))
    );
    // From all, faces without a file are written without one (the job then asks for it).
    let mut f = Form::load(&fields, &json!({ "geometry": {} }));
    assert_eq!(f.values["/geometry/select/faces#file"], "");
    f.values.insert("/geometry/select#".into(), "faces".into());
    f.values.insert("/geometry/select/faces".into(), "3".into());
    assert_eq!(
        f.build(&fields),
        Some(json!({ "geometry": { "select": { "faces": [2] } } }))
    );
    // A variant the editor does not offer keeps its file as the job has it.
    let other = vec![Field::new(
        "Selection",
        "/geometry/select",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![Variant::unit("all")],
        },
    )];
    let mut f = Form::load(&other, &v);
    assert_eq!(f.build(&other), Some(v));
}

#[test]
fn hostile_numbers_are_errors_not_panics() {
    let fields = vec![
        Field::req("n", "/n"),
        Field::new("i", "/i", Kind::Int { required: false }),
        Field::new(
            "l",
            "/l",
            Kind::IntList {
                first: 0,
                one: "item",
                many: "items",
            },
        ),
        Field::new(
            "m",
            "/m",
            Kind::Matrix {
                rows: 3,
                width: 4,
                cols: 0..4,
            },
        ),
        Field::new(
            "p",
            "/p",
            Kind::Nums {
                n: 3,
                required: false,
            },
        ),
    ];
    for bad in [
        "", "inf", "-inf", "NaN", "1e999", "0x10", "1,5", "--1", "١٢",
    ] {
        let mut f = Form::load(&fields, &json!({}));
        f.values.insert("/n".into(), bad.into());
        f.values.insert("/i".into(), bad.into());
        f.values.insert("/l".into(), format!("1, {bad}"));
        f.values.insert("/m/2/3".into(), bad.into());
        f.values.insert("/p/1".into(), bad.into());
        assert_eq!(f.build(&fields), None, "{bad:?}");
        assert!(f.errors.contains_key("/n"), "{bad:?}");
        assert!(f.errors.contains_key("/m/2/3"), "{bad:?}");
    }
    // A missing matrix loads as the identity.
    let f = Form::load(&fields, &json!({}));
    assert_eq!(f.values["/m/0/0"], "1");
    assert_eq!(f.values["/m/0/3"], "0");
}

#[test]
fn json_patch_changes_only_what_differs() {
    let old = json!({ "a": 1, "b": { "c": 2, "d": [1, 2] }, "gone": true });
    let new = json!({ "a": 1, "b": { "c": 3, "d": [1, 2, 3] }, "new/~": "x" });
    assert_eq!(
        json_patch("/setups/0", &old, &new),
        vec![
            json!({ "op": "remove", "path": "/setups/0/gone" }),
            json!({ "op": "replace", "path": "/setups/0/b/c", "value": 3 }),
            json!({ "op": "replace", "path": "/setups/0/b/d", "value": [1, 2, 3] }),
            json!({ "op": "add", "path": "/setups/0/new~1~0", "value": "x" }),
        ]
    );
    assert!(json_patch("", &old, &old).is_empty());
}

/// The 3D view follows the job: a job without a setup shows its parts (none yet, an empty
/// canvas, M2b.10), it reloads after an edit, and shows the toolpath once Calculate has
/// generated it.
#[test]
fn the_3d_view_follows_edits_and_calculate() {
    use crate::view3d::ViewState;
    let mut h = ui(shell_with(files()));
    click(&mut h, "New job");
    // A job without a setup: `view.scene` returns its parts in the job frame, here none.
    assert!(
        h.state()
            .log()
            .iter()
            .any(|r| r.id == "view.scene" && r.error.is_none())
    );
    assert!(matches!(h.state().view().state(), ViewState::Empty));

    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    let segments = |h: &Harness<'_, Shell>| match h.state().view().state() {
        ViewState::Ready(l) => Some(l.segments),
        _ => None,
    };
    assert_eq!(segments(&h), Some(0), "the part and stock, no toolpath yet");
    click(&mut h, "Calculate all");
    assert!(
        segments(&h).is_some_and(|n| n > 0),
        "the generated toolpath"
    );
    assert!(h.state().log().iter().all(|r| r.error.is_none()));
}

const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");

/// The 3D operations (M3.10): their editors add a Z-level roughing, a raster up to 45° and a
/// waterline from 45° (D53) to a job on a mesh part, each one `op.add`; the raster's editor
/// changes its stepover (mm) with one `op.update`, and a stepover wider than the tool is the
/// engine's error at the field, shown, the job unchanged.
#[test]
fn the_3d_operation_editors_add_and_change_zlevel_raster_and_waterline() {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/part.stl").to_owned(), BLOCK_STL.to_vec());
    let mut h = ui(shell_with(host));
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "ball6",
            "tool": {
                "number": 1, "name": "6 mm ball", "cutter": { "kind": "ball", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": {
                "path": crate::abs!("/w/part.stl"),
                "sha256": pathcraft_engine::sha256::hex(BLOCK_STL),
                "format": "stl"
            }
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": []
        }]
    });
    assert!(
        h.state_mut()
            .edit("job.open", json!({ "job": job }))
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    let feeds = [
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1500"),
        ("Plunge feed (mm/min)", "300"),
    ];

    // The editors' layout (M2b.4): the allowances, a raster's pattern and a waterline's
    // direction are under the collapsed Advanced section, opened here only while it is shut
    // (egui remembers it open from one editor to the next).
    let advanced = |h: &mut Harness<'_, Shell>, field: &str| {
        if h.query_by_label(field).is_none() {
            click(h, "Advanced operation fields");
        }
    };
    click(&mut h, "Toolpaths");
    click(&mut h, "Add Z-level roughing");
    type_into(&mut h, "Operation name", "rough");
    for (label, text) in feeds {
        type_into(&mut h, label, text);
    }
    type_into(&mut h, "Stepover (× Ø)", "0.3");
    advanced(&mut h, "Allowance XY (mm)");
    type_into(&mut h, "Allowance XY (mm)", "0.3");
    click(&mut h, "Add the operation");

    click(&mut h, "Add raster finishing");
    type_into(&mut h, "Operation name", "shallow");
    for (label, text) in feeds {
        type_into(&mut h, label, text);
    }
    type_into(&mut h, "Stepover (mm)", "1");
    advanced(&mut h, "Pattern");
    choose(&mut h, "Pattern", "One way");
    click(&mut h, "Slope limit");
    type_into(&mut h, "Greatest slope (deg)", "45");
    click(&mut h, "Add the operation");

    click(&mut h, "Add waterline");
    type_into(&mut h, "Operation name", "steep");
    for (label, text) in feeds {
        type_into(&mut h, label, text);
    }
    advanced(&mut h, "Direction");
    choose(&mut h, "Direction", "Conventional");
    // M2h.14: each region down to its bottom first.
    choose(&mut h, "Order", "Region by region");
    type_into(&mut h, "Step down (mm)", "1");
    click(&mut h, "Slope limit");
    type_into(&mut h, "Least slope (deg)", "45");
    click(&mut h, "Add the operation");

    let ops = h.state().job().unwrap()["setups"][0]["operations"].clone();
    assert_eq!(
        ops.as_array().map(Vec::len),
        Some(3),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(
        ops[0]["kind"],
        json!({ "zlevel": { "stepover": 0.3, "pattern": "offset", "angle": 0.0,
                            "direction": "climb" } })
    );
    assert_eq!(ops[0]["heights"]["allowance_xy"], json!(0.3));
    assert_eq!(
        ops[1]["kind"],
        json!({ "dropcutter": { "stepover": 1.0, "angle": 0.0, "pattern": "one_way",
                                "slope": { "max_deg": 45.0 } } })
    );
    assert_eq!(
        ops[2]["kind"],
        json!({ "waterline": { "direction": "conventional", "flat_levels": true,
                               "slope": { "min_deg": 45.0 }, "order": "region" } })
    );
    assert_eq!(ops[2]["heights"]["step_down"], json!(1.0));
    assert_eq!(
        ids(h.state()),
        [
            "command.list",
            "machine.list",
            "tools.load",
            "job.open",
            // Each editor checks the job its edit would leave before it sends the edit.
            "job.validate",
            "op.add",
            "job.validate",
            "op.add",
            "job.validate",
            "op.add"
        ]
    );

    // The raster's editor: one op.update.
    h.state_mut().ws.selection = Selection::Op("shallow".into());
    h.run();
    type_into(&mut h, "Stepover (mm)", "1.5");
    click(&mut h, "Apply operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][1];
    assert_eq!(op["kind"]["dropcutter"]["stepover"], json!(1.5));
    assert_eq!(ids(h.state()).last(), Some(&"op.update"));

    // Wider than the 6 mm ball: the validator marks the field, nothing is sent and the job is
    // unchanged.
    let before = h.state().job().cloned();
    type_into(&mut h, "Stepover (mm)", "10");
    click(&mut h, "Apply operation");
    assert_eq!(h.state().job().cloned(), before);
    assert_eq!(ids(h.state()).last(), Some(&"job.validate"));
    let m = h.state().problem_lines();
    assert!(
        m.iter()
            .any(|l| l.contains("/setups/0/operations/1/kind/dropcutter/stepover")),
        "{m:?}"
    );
    h.get_by_label_contains("⚠ 10 mm is more than the tool diameter 6 mm");
}

/// M4.11: the Toolpaths tab adds adaptive clearing with its own fields (its tool's note says it
/// makes its own entries, and it offers no entry or leads); a pocket's rest machining and feed
/// modulation are switches that reach the job; the validator marks a bad engagement target and
/// nothing is sent.
#[test]
fn the_adaptive_editor_and_the_rest_and_feed_modulation_switches_reach_the_job() {
    let mut h = ui(shell_with(files()));
    build_pocket_job(&mut h);
    let feeds = [
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1000"),
        ("Plunge feed (mm/min)", "300"),
    ];
    let advanced = |h: &mut Harness<'_, Shell>, field: &str| {
        if h.query_by_label(field).is_none() {
            click(h, "Advanced operation fields");
        }
    };

    click(&mut h, "Toolpaths");
    click(&mut h, "Add adaptive clearing");
    h.get_by_label_contains(crate::editors::ADAPTIVE_ENTRY_NOTE);
    type_into(&mut h, "Operation name", "clear");
    for (label, text) in feeds {
        type_into(&mut h, label, text);
    }
    type_into(&mut h, "Bottom (mm)", "-4");
    type_into(&mut h, "Engagement target (deg)", "80");
    type_into(&mut h, "Stepover (× Ø)", "0.15");
    advanced(&mut h, "Corner radius (mm)");
    // The radii show the defaults of the 6 mm tool; no entry or lead is offered.
    for label in ["Entry", "Lead-in", "Lead-out", "Ramp feed (mm/min)"] {
        assert!(h.query_by_label(label).is_none(), "{label}");
    }
    type_into(&mut h, "Corner radius (mm)", "0.5");
    choose(&mut h, "Direction", "Conventional");
    click(&mut h, "Add the operation");
    let ops = h.state().job().unwrap()["setups"][0]["operations"].clone();
    assert_eq!(
        ops.as_array().map(Vec::len),
        Some(2),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(ops[1]["id"], json!("clear"));
    assert_eq!(
        ops[1]["kind"],
        json!({ "adaptive": { "target_engagement_deg": 80.0, "stepover": 0.15,
                              "corner_radius": 0.5, "direction": "conventional",
                              "feed_modulation": true } })
    );
    assert_eq!(ops[1]["linking"]["entry"], json!("plunge"));

    // A target beyond a full slot: the validator marks the field and nothing is sent.
    let before = h.state().job().cloned();
    type_into(&mut h, "Engagement target (deg)", "200");
    click(&mut h, "Apply operation");
    assert_eq!(h.state().job().cloned(), before);
    assert_eq!(ids(h.state()).last(), Some(&"job.validate"));
    let m = h.state().problem_lines();
    assert!(
        m.iter()
            .any(|l| l.contains("/setups/0/operations/1/kind/adaptive/target_engagement_deg")),
        "{m:?}"
    );
    h.get_by_label_contains("⚠ must be from 10 to 180 degrees");

    // The pocket's feed modulation (Advanced), one op.update.
    h.state_mut().ws.selection = Selection::Op("pocket".into());
    h.run();
    advanced(&mut h, "Feed modulation");
    click(&mut h, "Feed modulation");
    click(&mut h, "Apply operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][0];
    assert_eq!(op["kind"]["pocket"]["feed_modulation"], json!(true));
    assert_eq!(ids(h.state()).last(), Some(&"op.update"));
    // Rest machining, off and absent, is not written (`Field::omit_false`).
    assert_eq!(
        h.state()
            .log()
            .iter()
            .rfind(|r| r.id == "op.update")
            .unwrap()
            .params,
        json!({ "id": "pocket", "changes": { "kind": { "pocket": { "feed_modulation": true } } } })
    );

    // A rest pocket after it: the switch is among the pocket's own fields.
    click(&mut h, "Add pocket");
    type_into(&mut h, "Operation name", "rest");
    for (label, text) in feeds {
        type_into(&mut h, label, text);
    }
    type_into(&mut h, "Bottom (mm)", "-4");
    click(&mut h, "Rest machining");
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][2];
    assert_eq!(op["id"], json!("rest"), "{:?}", h.state().problem_lines());
    assert_eq!(op["kind"]["pocket"]["rest"], json!(true));
    assert_eq!(op["kind"]["pocket"]["feed_modulation"], json!(false));
}

/// M4.7: the Z-level editor's *Adaptive passes* switch shows adaptive clearing's fields and
/// writes them as the operation's `adaptive`, feed modulation on as the format's default; with
/// it the validator refuses a ball end mill at the tool, and nothing is sent.
#[test]
fn the_zlevel_editor_switches_adaptive_passes_on() {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/part.stl").to_owned(), BLOCK_STL.to_vec());
    let mut h = ui(shell_with(host));
    let tool = |id: &str, n: u32, kind: &str| {
        json!({
            "id": id,
            "tool": {
                "number": n, "name": id, "cutter": { "kind": kind, "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        })
    };
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [tool("flat6", 1, "flat"), tool("ball6", 2, "ball")],
        "parts": [{
            "id": "block",
            "source": {
                "path": crate::abs!("/w/part.stl"),
                "sha256": pathcraft_engine::sha256::hex(BLOCK_STL),
                "format": "stl"
            }
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": []
        }]
    });
    assert!(
        h.state_mut()
            .edit("job.open", json!({ "job": job }))
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    click(&mut h, "Toolpaths");
    click(&mut h, "Add Z-level roughing");
    type_into(&mut h, "Operation name", "rough");
    for (label, text) in [
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1500"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        type_into(&mut h, label, text);
    }
    // Off: none of its fields is shown, Advanced opened too.
    let advanced = [
        "Feed modulation",
        "Smoothing radius (mm)",
        "Corner radius (mm)",
        "Loop radius (mm)",
        "Adaptive direction",
    ];
    assert!(h.query_by_label("Engagement target (deg)").is_none());
    click(&mut h, "Advanced operation fields");
    for label in advanced {
        assert!(h.query_by_label(label).is_none(), "{label} while off");
    }
    click(&mut h, "Advanced operation fields");
    // On: the engagement and the stepover in the main section, the rest under Advanced
    // (M2l.16).
    click(&mut h, "Adaptive passes");
    for label in ["Engagement target (deg)", "Adaptive stepover (× Ø)"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    for label in advanced {
        assert!(
            h.query_by_label(label).is_none(),
            "{label} under the folded Advanced"
        );
    }
    click(&mut h, "Advanced operation fields");
    for label in advanced {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    // Off again: they go from Advanced too.
    click(&mut h, "Adaptive passes");
    assert!(h.query_by_label("Smoothing radius (mm)").is_none());
    click(&mut h, "Adaptive passes");
    type_into(&mut h, "Engagement target (deg)", "100");
    click(&mut h, "Add the operation");
    let ops = h.state().job().unwrap()["setups"][0]["operations"].clone();
    assert_eq!(
        ops.as_array().map(Vec::len),
        Some(1),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(
        ops[0]["kind"],
        json!({ "zlevel": { "stepover": 0.4, "pattern": "offset", "angle": 0.0,
                            "direction": "climb",
                            "adaptive": { "target_engagement_deg": 100.0, "stepover": 0.2,
                                          "direction": "climb", "feed_modulation": true } } })
    );

    // A ball end mill with adaptive passes: marked at the tool, nothing sent.
    let sent = ids(h.state()).len();
    h.state_mut().ws.selection = Selection::Op("rough".into());
    h.run();
    choose(&mut h, "Tool", "ball6");
    click(&mut h, "Apply operation");
    assert_eq!(
        h.state().job().unwrap()["setups"][0]["operations"][0]["tool"],
        json!("flat6")
    );
    assert!(
        ids(h.state())
            .iter()
            .skip(sent)
            .all(|id| *id != "op.update"),
        "{:?}",
        ids(h.state())
    );
    // Switched off again, the ball is taken and the member is gone.
    click(&mut h, "Adaptive passes");
    click(&mut h, "Apply operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][0];
    assert_eq!(op["tool"], json!("ball6"));
    assert!(op["kind"]["zlevel"].get("adaptive").is_none(), "{op}");
}

/// M2l.16: *Add 3D* and *Add laser* are greyed where the job or its machine cannot use them,
/// with the reason in their tooltip and in the setup's Operations menu: a job of drawings has no
/// 3D part; a machine without a laser head (the library's GRBL router) cannot burn. On a laser
/// machine the laser buttons are on, also while the job has no laser: the new operation's editor
/// offers *Add laser head* then (M2m.3).
#[test]
fn add_3d_and_add_laser_are_greyed_with_the_reason() {
    let mut h = ui(shell_with(files()));
    let mut job = expected_pocket_job();
    job["setups"][0]["operations"] = json!([]);
    let opened = h
        .state_mut()
        .edit("job.open", json!({ "job": job.clone() }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    click(&mut h, "Toolpaths");
    let disabled =
        |h: &Harness<'_, Shell>, label: &str| h.get_by_label(label).accesskit_node().is_disabled();
    let no_3d = "The job has no 3D part: import an STL, 3MF or STEP part first";
    let no_machine_laser =
        "The machine has no laser head: choose a machine with one on the job tree's Machine node";
    for (kind, label) in crate::ribbon::OP_KINDS {
        let why = h.state().kind_unusable(kind);
        let expected = if crate::ribbon::KINDS_3D.contains(&kind) {
            Some(no_3d)
        } else if crate::ribbon::KINDS_LASER.contains(&kind) {
            Some(no_machine_laser)
        } else {
            None
        };
        assert_eq!(why.as_deref(), expected, "{kind}");
        assert_eq!(disabled(&h, label), expected.is_some(), "{label}");
    }
    // The tooltip says why.
    h.get_by_label("Add Z-level roughing").hover();
    h.run();
    h.get_by_label_contains(no_3d);
    // The setup's Operations menu, the same.
    let entries = h.state().menu_entries(&Selection::Group(
        "top".into(),
        crate::workspace::SetupGroup::Operations,
    ));
    let entry = entries
        .iter()
        .find(|e| e.label == "Add laser fill")
        .unwrap();
    assert_eq!(entry.disabled.as_deref(), Some(no_machine_laser));

    // A laser machine, without a laser in the job.
    job["machine"] = json!({ "inline": serde_json::from_str::<Value>(include_str!(
        "../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap() });
    let opened = h
        .state_mut()
        .edit("job.open", json!({ "job": job, "discard": true }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    assert_eq!(h.state().kind_unusable("laser_line"), None);
    for label in ["Add laser line", "Add laser fill"] {
        assert!(!disabled(&h, label), "{label}");
    }
    assert!(disabled(&h, "Add waterline"));
}
