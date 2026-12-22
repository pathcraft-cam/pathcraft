//! M6.16: rotary setups in the desktop UI (`crate::rotary`). The setup editor offers the
//! machine's part-side rotary joints and keeps the clearance in step with the workholding; the
//! operation editor edits the index angle and leaves any other tool axis alone; every change
//! is one `job.edit` or `op.update`.

use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::rotary::RotaryAxes;
use crate::rotary::RotaryJoint;
use serde_json::Value;
use serde_json::json;

const ROTARY_MACHINE: &str = include_str!("../../../machines/generic-linuxcnc-4axis-400x300.json");
const BAR_PATH: &str = crate::abs!("/w/bar.stl");

/// A box from `lo` to `hi` as binary STL (12 triangles, outward normals).
fn box_stl(lo: [f32; 3], hi: [f32; 3]) -> Vec<u8> {
    let c =
        |i: usize| -> [f32; 3] { [0, 1, 2].map(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] }) };
    let tris = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let mut out = vec![b' '; 80];
    out.extend_from_slice(&12u32.to_le_bytes());
    for t in tris {
        out.extend_from_slice(&[0u8; 12]);
        for i in t {
            for x in c(i) {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0u8; 2]);
    }
    out
}

/// The shell with the 4-axis LinuxCNC mill in its library and a 24 × 24 bar 20 mm long on
/// its A axis, from a 30 × 30 block: facing `a0` at A = 0 and `a90` at A = 90, and `plain`,
/// whose tool axis the file leaves out. `edit` changes the job first.
fn bar(edit: impl Fn(&mut Value)) -> Harness<'static, Shell> {
    let stl = box_stl([0.0, -12.0, -12.0], [20.0, 12.0, 12.0]);
    let mut host = MemHost::default();
    host.files.insert(BAR_PATH.to_owned(), stl.clone());
    let mut machines = library();
    let m = pathcraft_job::Machine::from_json(ROTARY_MACHINE).unwrap();
    machines.insert(m.id.clone(), m);
    let shell = Shell::new(Box::new(EngineDispatch::over(Box::new(host), machines)));
    let mut h = harness_sized(shell, TALL);
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let face = |id: &str, a: Option<f64>| {
        let mut op = json!({ "id": id, "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                             "heights": { "bottom": 12 } });
        if let Some(a) = a {
            op["tool_axis"] = json!({ "indexed": { "joints": { "A": a } } });
        }
        op
    };
    let mut job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "square bar" },
        "machine": { "ref": { "id": "generic-linuxcnc-4axis-400x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 60, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": BAR_PATH,
                    "sha256": pathcraft_engine::sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "bar",
            "stock": { "shape": { "box": { "min": [0, -15, -15], "max": [20, 15, 15] } },
                       "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": [face("a0", Some(0.0)), face("a90", Some(90.0)), face("plain", None)]
        }]
    });
    edit(&mut job);
    assert!(
        h.state_mut()
            .edit("job.open", json!({ "job": job }))
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn choose(h: &mut Harness<'_, Shell>, label: &str, option: &str) {
    Script::new(h).choose(label, option);
}

fn shown(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.query_by_label(label).is_some()
}

fn setup(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap()["setups"][0].clone()
}

/// The commands that change the job, as many as the shell sent.
fn edits(h: &Harness<'_, Shell>) -> Vec<String> {
    let ids = ["job.edit", "op.update", "op.add"];
    h.state()
        .log()
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()))
        .map(|r| r.id.clone())
        .collect()
}

#[test]
fn the_machines_rotary_axes_come_from_the_library_or_the_inline_machine() {
    let summary = json!({ "axes": [
        { "name": "X", "kind": "linear" },
        { "name": "A", "kind": "rotary", "part_side": true, "range_deg": [-120.0, 120.0] },
        { "name": "C", "kind": "rotary", "removable": true },
    ] });
    let r = RotaryAxes::of_summary(&summary);
    assert_eq!(
        r.joints,
        vec![RotaryJoint {
            name: "A".into(),
            range_deg: Some([-120.0, 120.0])
        }]
    );
    assert!(r.removable);
    let file: Value = serde_json::from_str(ROTARY_MACHINE).unwrap();
    let r = RotaryAxes::of_machine_file(&file);
    assert_eq!(r.names(), vec!["A".to_owned()]);
    assert_eq!(r.joint("A").unwrap().range_deg, None);
    assert!(!r.removable);
    assert_eq!(RotaryAxes::of_summary(&json!({})), RotaryAxes::default());
}

/// The setup editor offers the machine's part-side rotary joint as a choice; choosing *On the
/// table* while the clearance is the derived cylinder turns it into the derived plane, and back;
/// the edit is one `job.edit`.
#[test]
fn the_clearance_follows_the_workholding_in_one_edit() {
    let mut h = bar(|job| {
        // Start on the table, the derived plane, the ops at 0° (fixed +Z).
        let s = &mut job["setups"][0];
        s["workholding"] = json!("table");
        s.as_object_mut().unwrap().remove("clearance");
        let ops = s["operations"].as_array_mut().unwrap();
        ops.retain(|o| o["id"] == "plain");
    });
    click(&mut h, "Properties of bar");
    click(&mut h, "Advanced setup fields");
    assert_eq!(
        h.get_by_label("Clearance").value().as_deref(),
        Some("Plane (safe height)")
    );
    let before = edits(&h).len();
    choose(&mut h, "Workholding", "On a rotary axis");
    choose(&mut h, "Rotary joint", "A");
    h.run();
    assert_eq!(
        h.get_by_label("Clearance").value().as_deref(),
        Some("Cylinder (about the rotary axis)")
    );
    // A has no removable unit: no mounting switch.
    assert!(!shown(&h, "Rotary unit mounted"));
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    let s = setup(&h);
    assert_eq!(
        s["workholding"],
        json!({ "rotary": { "joint": "A" } }),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(s["clearance"], json!({ "cylinder": {} }));
    assert_eq!(edits(&h)[before..], ["job.edit".to_owned()]);

    // Back on the table: the derived plane again.
    click(&mut h, "Properties of bar");
    if !shown(&h, "Workholding") {
        click(&mut h, "Advanced setup fields");
    }
    choose(&mut h, "Workholding", "On the table");
    h.run();
    assert_eq!(
        h.get_by_label("Clearance").value().as_deref(),
        Some("Plane (safe height)")
    );
}

/// A radius the user typed is never replaced: the clearance stays the cylinder, and the
/// validator marks the pairing.
#[test]
fn a_typed_radius_keeps_the_cylinder() {
    let mut h = bar(|job| {
        job["setups"][0]["clearance"] = json!({ "cylinder": { "safe_r": 40 } });
    });
    click(&mut h, "Properties of bar");
    click(&mut h, "Advanced setup fields");
    assert_eq!(
        h.get_by_label("Safe radius (mm)").value().as_deref(),
        Some("40")
    );
    choose(&mut h, "Workholding", "On the table");
    h.run();
    assert_eq!(
        h.get_by_label("Clearance").value().as_deref(),
        Some("Cylinder (about the rotary axis)")
    );
}

/// A removable rotary unit (D44) adds the mounting switch, on where the file leaves it out.
#[test]
fn a_removable_unit_has_a_mounting_switch() {
    let removable = RotaryAxes {
        joints: vec![RotaryJoint {
            name: "A".into(),
            range_deg: None,
        }],
        removable: true,
    };
    let around = crate::stock_size::Around::NoPart;
    let mut labels = Vec::new();
    crate::form::walk(
        &crate::editors::setup_fields_in(&[], &around, crate::units::Units::Mm, &removable),
        true,
        &mut |f, _| labels.push((f.label.clone(), f.absent_on)),
    );
    assert!(labels.contains(&("Rotary unit mounted".to_owned(), true)));
    let mut labels = Vec::new();
    crate::form::walk(
        &crate::editors::setup_fields_in(
            &[],
            &around,
            crate::units::Units::Mm,
            &RotaryAxes::default(),
        ),
        true,
        &mut |f, _| labels.push(f.label.clone()),
    );
    assert!(!labels.iter().any(|l| l == "Rotary unit mounted"));
}

/// The operation editor edits the index angle with one `op.update`; an edit of another field
/// of an operation with the fixed +Z (0° on the setup) leaves its tool axis as it is; a new
/// operation on the setup starts at 0°.
#[test]
fn the_index_angle_is_edited_in_the_operation_editor() {
    let mut h = bar(|_| {});
    click(&mut h, "Operation a90");
    assert_eq!(
        h.get_by_label("Index angle (deg)").value().as_deref(),
        Some("90")
    );
    let before = edits(&h).len();
    type_into(&mut h, "Index angle (deg)", "180");
    click(&mut h, "Apply operation");
    let op = &setup(&h)["operations"][1];
    assert_eq!(
        op["tool_axis"],
        json!({ "indexed": { "joints": { "A": 180.0 } } }),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(edits(&h)[before..], ["op.update".to_owned()]);

    // An operation with the fixed +Z shows 0° and keeps its axis when another field changes.
    click(&mut h, "Operation plain");
    assert_eq!(
        h.get_by_label("Index angle (deg)").value().as_deref(),
        Some("0")
    );
    type_into(&mut h, "Cut feed (mm/min)", "900");
    click(&mut h, "Apply operation");
    let op = &setup(&h)["operations"][2];
    assert_eq!(op["feeds"]["cut"], json!(900.0));
    // As the job has it: the engine reads a missing tool axis as the fixed +Z.
    assert_eq!(
        op["tool_axis"],
        json!({ "fixed": [0.0, 0.0, 1.0] }),
        "{op:#}"
    );

    // A new operation on the setup starts at 0°.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add facing");
    assert_eq!(
        h.get_by_label("Index angle (deg)").value().as_deref(),
        Some("0")
    );
}

/// A tool axis the index-angle field does not edit (here an index on two joints) is shown in
/// words and kept as it is, never read as +Z or rewritten (rule 7).
#[test]
fn another_tool_axis_is_kept_as_it_is() {
    let op = json!({ "tool_axis": { "indexed": { "joints": { "A": 10.0, "B": 5.0 } } } });
    assert!(!crate::rotary::index_editable(&op, "A"));
    assert_eq!(crate::rotary::shown_op(&op, "A"), op);
    assert!(!crate::rotary::index_editable(
        &json!({ "tool_axis": { "wrapped": { "joint": "A" } } }),
        "A"
    ));
    assert!(!crate::rotary::index_editable(
        &json!({ "tool_axis": { "fixed": [0, -1, 0] } }),
        "A"
    ));
    assert!(crate::rotary::index_editable(
        &json!({ "tool_axis": { "fixed": [0, 0, 1] } }),
        "A"
    ));
    // keep_axis: an index left at 0 over a fixed +Z gives the fixed +Z back; a change is kept.
    let old = json!({ "tool_axis": { "fixed": [0.0, 0.0, 1.0] } });
    let mut new = crate::rotary::shown_op(&old, "A");
    crate::rotary::keep_axis(&old, &mut new, "A");
    assert_eq!(new, old);
    let mut turned = json!({ "tool_axis": crate::rotary::indexed_axis("A", 45.0) });
    crate::rotary::keep_axis(&old, &mut turned, "A");
    assert_eq!(crate::rotary::index_deg(&turned, "A"), Some(45.0));
}

/// The job tree names the joint a setup turns on and each operation's index angle.
#[test]
fn the_job_tree_names_the_joint_and_the_index() {
    let mut h = bar(|_| {});
    let value = |h: &Harness<'_, Shell>, label: &str| h.get_by_label(label).value().unwrap();
    assert!(value(&h, "Operation a90").contains("A 90°"));
    assert!(!value(&h, "Operation plain").contains('°'));
    click(&mut h, "Unfold Properties of bar");
    assert!(value(&h, "Workholding of bar").ends_with("On rotary axis A"));
}
