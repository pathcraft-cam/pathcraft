//! M2m.3, the job's lasers in the app: *Add tool* offers a laser on a machine with a laser
//! head and only there; a laser is added, copied from the tool library, edited, renamed with
//! the operations burning with it and removed, each one `job.edit`; a new laser operation of a
//! job without a laser offers *Add laser head*.

use super::*;
use crate::editors::lasers::*;
use crate::harness::NodeT;

/// The pocket job on a machine with a laser head, its machine inline.
fn laser_job() -> Harness<'static, Shell> {
    let mut h = pocket_job();
    let machine: Value = serde_json::from_str(include_str!(
        "../../../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap();
    // Its spindle turns at most 12000 rpm.
    let edited = h.state_mut().edit(
        "job.edit",
        json!({
            "patch": [
                { "op": "replace", "path": "/machine", "value": { "inline": machine } },
                { "op": "replace", "path": "/setups/0/operations/0/feeds/rpm", "value": 12000 },
            ],
            "summary": "a laser machine",
        }),
    );
    assert!(edited.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    assert!(h.state().machine_has_laser());
    h
}

/// The laser editor's power range, under Advanced.
fn open_advanced(h: &mut Harness<'_, Shell>) {
    if !shown(h, "Lowest power (× full)") {
        click(h, "Advanced laser fields");
    }
}

fn job(h: &Harness<'_, Shell>) -> Value {
    h.state().job().cloned().unwrap()
}

fn undo_len(h: &Harness<'_, Shell>) -> usize {
    h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
}

/// A burning operation of the pocket's setup with laser `tool`, added with one `job.edit`.
fn add_laser_line(h: &mut Harness<'_, Shell>, tool: &str) {
    let op = json!({
        "id": "burn", "tool": tool,
        "geometry": { "part": "plate" },
        "kind": { "laser_line": { "power": 0.5 } },
        "feeds": { "rpm": 0, "cut": 300, "plunge": 300 },
    });
    let edited = h.state_mut().edit(
        "job.edit",
        json!({
            "patch": [{ "op": "add", "path": "/setups/0/operations/-", "value": op }],
            "summary": "a laser line",
        }),
    );
    assert!(edited.is_some(), "{:?}", h.state().problem_lines());
    h.run();
}

/// On a machine without a laser head, the New tool editor offers no laser.
#[test]
fn add_tool_offers_no_laser_without_a_laser_head() {
    let mut h = pocket_job();
    assert!(!h.state().machine_has_laser());
    click(&mut h, "Job");
    click(&mut h, "Add tool");
    assert!(shown(&h, "Tool name"));
    assert!(!shown(&h, ADD_LASER));
}

/// A laser added in its editor: every number of its beam typed in (none is a default), its
/// description the name when left empty; then its power range edited, and a power range the
/// validator refuses marked beside its field with nothing sent.
#[test]
fn a_laser_is_added_and_edited() {
    let mut h = laser_job();
    click(&mut h, "Job");
    click(&mut h, "Add tool");
    click(&mut h, ADD_LASER);
    assert_eq!(h.state().selection(), &Selection::NewLaser);
    assert!(h.state().tree_row(crate::job_tree::NEW_LASER).is_some());
    let undo = undo_len(&h);
    for (label, text) in [
        ("Laser name", "diode"),
        ("Spot diameter (mm)", "0.2"),
        ("Focus distance (mm)", "20"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, ADD_THE_LASER);
    assert_eq!(undo_len(&h), undo + 1, "{:?}", h.state().problem_lines());
    assert_eq!(
        job(&h)["lasers"],
        json!([{ "id": "diode",
                 "laser": { "name": "diode", "spot_d": 0.2, "focus_distance": 20.0 } }])
    );
    assert_eq!(h.state().selection(), &Selection::Laser("diode".into()));
    assert!(h.state().tree_row("Laser diode").is_some());

    type_into(&mut h, "Laser description", "5 W diode");
    open_advanced(&mut h);
    type_into(&mut h, "Lowest power (× full)", "0.05");
    type_into(&mut h, "Highest power (× full)", "0.9");
    click(&mut h, APPLY_LASER);
    assert_eq!(
        job(&h)["lasers"][0]["laser"],
        json!({ "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20.0,
                "power_min": 0.05, "power_max": 0.9 })
    );
    // A new laser with nothing typed: its required fields keep it from being added.
    click(&mut h, "Add tool");
    click(&mut h, ADD_LASER);
    let undo = undo_len(&h);
    click(&mut h, ADD_THE_LASER);
    assert_eq!(undo_len(&h), undo);
    assert_eq!(h.state().selection(), &Selection::NewLaser);
    click(&mut h, CLOSE_NEW_LASER);
    click(&mut h, "Laser diode");
    // A lowest power above the highest: the validator's error at its field, nothing sent.
    let before = job(&h);
    type_into(&mut h, "Lowest power (× full)", "0.95");
    click(&mut h, APPLY_LASER);
    assert_eq!(job(&h), before);
    let m = h.state().problem_lines();
    assert!(
        m.iter().any(|l| l.contains("/lasers/0/laser/power_min")),
        "{m:?}"
    );
}

/// A laser renamed in its editor takes the operations burning with it along, in one undo
/// step, and stays selected; a tool's name is refused. Removed while an operation burns with
/// it, the job refuses; once the operation is gone, its bin removes it.
#[test]
fn a_laser_is_renamed_with_its_operations_and_removed() {
    let mut h = laser_job();
    let laser = json!({ "id": "diode",
        "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } });
    let added = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/lasers", "value": [laser] }],
                "summary": "a laser" }),
    );
    assert!(added.is_some(), "{:?}", h.state().problem_lines());
    // The pocket's milling operation goes: a setup works with one head.
    let removed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0/operations/0" }],
                "summary": "no pocket" }),
    );
    assert!(removed.is_some(), "{:?}", h.state().problem_lines());
    add_laser_line(&mut h, "diode");
    click(&mut h, "Laser diode");
    // A tool's name: refused, nothing sent.
    let before = job(&h);
    type_into(&mut h, "Laser name", "flat6");
    click(&mut h, APPLY_LASER);
    assert_eq!(job(&h), before);
    // A free name: the laser and its operation in one step.
    let undo = undo_len(&h);
    type_into(&mut h, "Laser name", "co2");
    click(&mut h, APPLY_LASER);
    assert_eq!(undo_len(&h), undo + 1, "{:?}", h.state().problem_lines());
    let j = job(&h);
    assert_eq!(j["lasers"][0]["id"], "co2");
    assert_eq!(j["setups"][0]["operations"][0]["tool"], "co2");
    assert_eq!(h.state().selection(), &Selection::Laser("co2".into()));

    // Its operation burns with it: the removal is refused and the job unchanged.
    let before = job(&h);
    click(&mut h, &format!("{}co2", crate::job_tree::REMOVE_LASER));
    assert_eq!(job(&h), before);
    let removed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0/operations/0" }],
                "summary": "no burn" }),
    );
    assert!(removed.is_some());
    h.run();
    click(&mut h, &format!("{}co2", crate::job_tree::REMOVE_LASER));
    let lasers = job(&h)["lasers"].clone();
    assert!(
        lasers.as_array().is_none_or(Vec::is_empty),
        "{lasers}: {:?}",
        h.state().problem_lines()
    );
    assert!(h.state().tree_row("Laser co2").is_none());
}

/// A laser of the user's tool library is copied into the job (its data, not its notes or demo
/// mark), under its own name, and under the next free one when the job has that name.
#[test]
fn a_library_laser_is_copied_into_the_job() {
    let mut h = laser_job();
    let laser = json!({ "id": "diode", "laser": { "name": "5 W diode", "spot_d": 0.2,
        "focus_distance": 20.0 }, "notes": "measured", "demo": true });
    let library = {
        let l = h.state_mut().libraries.first_mut().unwrap();
        l.lasers.push(laser.clone());
        l.name.clone()
    };
    click(&mut h, "Job");
    for want in ["diode", "diode-2"] {
        click(&mut h, "Add tool");
        click(&mut h, ADD_LASER);
        click(&mut h, &copy_label("diode", &library));
        assert_eq!(h.state().selection(), &Selection::Laser(want.into()));
    }
    let lasers = job(&h)["lasers"].clone();
    assert_eq!(lasers[0], json!({ "id": "diode", "laser": laser["laser"] }));
    assert_eq!(lasers[1]["id"], "diode-2");
    assert_eq!(lasers[1]["laser"], laser["laser"]);
}

/// A new laser operation of a job without a laser says so and offers *Add laser head*, which opens
/// the new laser's editor; on a machine without a laser head it says to choose one first. There
/// the ribbon's laser buttons are greyed with that reason (M2l.16), so the editor is reached by
/// its selection.
#[test]
fn a_laser_operation_without_a_laser_offers_add_laser() {
    let mut h = laser_job();
    // A laser setup has no milling operation.
    let removed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0/operations/0" }],
                "summary": "no pocket" }),
    );
    assert!(removed.is_some());
    h.run();
    click(&mut h, "Toolpaths");
    click(&mut h, "Add laser line");
    h.get_by_label_contains("No laser to choose: the job has none. Add laser head makes one");
    click(&mut h, ADD_LASER);
    assert_eq!(h.state().selection(), &Selection::NewLaser);

    let mut h = pocket_job();
    click(&mut h, "Toolpaths");
    assert!(
        h.get_by_label("Add laser line")
            .accesskit_node()
            .is_disabled()
    );
    h.state_mut().select(Selection::NewOp("laser_line".into()));
    h.run();
    h.get_by_label_contains("its machine has no laser head");
    assert!(!shown(&h, ADD_LASER));
}

/// The machine library says which machines have a laser head (`machine.list`'s `laser`), and
/// the shell reads it for a machine named by id.
#[test]
fn the_machine_list_says_which_machines_have_a_laser() {
    let mut h = pocket_job();
    let laser = json!({ "id": "dc-laser", "name": "a laser machine", "laser": true });
    h.state_mut().ws.machines.push(laser);
    assert!(!h.state().machine_has_laser());
    let edited = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/machine",
                            "value": { "ref": { "id": "generic-grbl-300x300" } } }],
                "summary": "same" }),
    );
    let _ = edited;
    let id = job(&h)["machine"]["ref"]["id"].clone();
    for m in &mut h.state_mut().ws.machines {
        if m["id"] == id {
            m["laser"] = json!(true);
        }
    }
    assert!(h.state().machine_has_laser());
}
