//! M7.17: tool axes that turn while they cut in the desktop UI (`crate::rotary`). On a setup held
//! on a rotary axis the operation editor's *Tool axis* is a choice of an index angle, a
//! drawing wrapped onto a cylinder about the axis, or the axis turning as it cuts; every
//! change is one `op.update`, and a pairing the engine refuses is marked beside the field by
//! its message, never left out of the choice.

use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::rotary_tests::ROTARY_MACHINE;
use crate::rotary_tests::choose;
use crate::rotary_tests::click;
use crate::rotary_tests::edits;
use crate::rotary_tests::setup;
use crate::rotary_tests::type_into;
use serde_json::Value;
use serde_json::json;

const DRAWING: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const DRAWING_PATH: &str = crate::abs!("/w/plate.dxf");

/// The shell with the 4-axis LinuxCNC mill and cylinder stock of radius 20, 80 mm long on its
/// A axis, the WCS origin on the axis: `slot`, a profile of a 60 × 40 drawing wrapped onto the
/// stock, and `a0`, facing at A = 0. `edit` changes the job first.
pub(crate) fn wrapped_bar(edit: impl Fn(&mut Value)) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(DRAWING_PATH.to_owned(), DRAWING.to_vec());
    let mut machines = library();
    let m = pathcraft_job::Machine::from_json(ROTARY_MACHINE).unwrap();
    machines.insert(m.id.clone(), m);
    let shell = Shell::new(Box::new(EngineDispatch::over(Box::new(host), machines)));
    let mut h = harness_sized(shell, TALL);
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let mut job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "wrapped" },
        "machine": { "ref": { "id": "generic-linuxcnc-4axis-400x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 3 }, "flute_length": 20,
            "shank_d": 3, "stickout": 30, "gauge_length": 60, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "d", "source": { "path": DRAWING_PATH,
                    "sha256": pathcraft_engine::sha256::hex(DRAWING), "format": "dxf" } }],
        "setups": [{
            "id": "bar",
            "stock": { "shape": { "cylinder": {
                "axis": [1, 0, 0], "center": [30, 0, 0], "radius": 20, "length": 80 } },
                "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "operations": [
                { "id": "slot", "tool": "t", "kind": { "profile": {} },
                  "tool_axis": { "wrapped": { "joint": "A" } }, "geometry": { "part": "d" },
                  "feeds": feeds, "heights": { "bottom": -1 } },
                { "id": "a0", "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                  "tool_axis": { "indexed": { "joints": { "A": 0 } } },
                  "heights": { "bottom": 18 } }
            ]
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

/// A wrapped profile shows its axis as *Wrapped* about the setup's joint; its radius, left to
/// the stock's, is typed; it turns into an index angle and back into a wrap, then the axis
/// turning as it cuts. Each change is one `op.update`.
#[test]
fn the_tool_axis_is_an_index_a_wrap_or_simultaneous() {
    let mut h = wrapped_bar(|_| {});
    click(&mut h, "Operation slot");
    assert!(h.query_by_label("Wrap radius (mm)").is_some());
    let before = edits(&h).len();
    type_into(&mut h, "Wrap radius (mm)", "19");
    click(&mut h, "Apply operation");
    let axis = |h: &Harness<'_, Shell>| setup(h)["operations"][0]["tool_axis"].clone();
    assert_eq!(
        axis(&h),
        json!({ "wrapped": { "joint": "A", "radius": 19.0 } }),
        "{:?}",
        h.state().problem_lines()
    );
    choose(&mut h, "Tool axis", "Indexed");
    type_into(&mut h, "Index angle (deg)", "30");
    click(&mut h, "Apply operation");
    assert_eq!(axis(&h), json!({ "indexed": { "joints": { "A": 30.0 } } }));
    // Back to a wrap: the joint is the setup's, filled in; the radius the stock's.
    choose(&mut h, "Tool axis", "Wrapped");
    click(&mut h, "Apply operation");
    assert_eq!(
        axis(&h),
        json!({ "wrapped": { "joint": "A" } }),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(edits(&h)[before..], ["op.update", "op.update", "op.update"]);
}

/// A pairing the job refuses is marked beside *Tool axis* by the validator's message and
/// nothing is sent: facing wrapped onto the cylinder, a profile turning as it cuts. The
/// choice is never narrowed to what a kind takes (architecture §9.1).
#[test]
fn a_tool_axis_the_kind_cannot_take_is_marked_with_the_reason() {
    let mut h = wrapped_bar(|_| {});
    click(&mut h, "Operation a0");
    let before = edits(&h).len();
    choose(&mut h, "Tool axis", "Wrapped");
    click(&mut h, "Apply operation");
    assert_eq!(edits(&h).len(), before);
    h.get_by_label_contains("`facing` is not wrapped onto a cylinder");
    assert_eq!(
        setup(&h)["operations"][1]["tool_axis"],
        json!({ "indexed": { "joints": { "A": 0.0 } } })
    );
    click(&mut h, "Operation slot");
    choose(&mut h, "Tool axis", "Simultaneous");
    click(&mut h, "Apply operation");
    assert_eq!(edits(&h).len(), before, "{:?}", h.state().problem_lines());
    assert_eq!(
        setup(&h)["operations"][0]["tool_axis"],
        json!({ "wrapped": { "joint": "A" } })
    );
}

/// Faces and edges are picked with the part at one index angle; a wrapped or simultaneous
/// operation has none, which the reason says.
#[test]
fn faces_are_not_picked_for_an_axis_that_turns() {
    let mut h = wrapped_bar(|_| {});
    click(&mut h, "Operation slot");
    h.run();
    let why = h.state().rotary_pick_why_not("op:slot").unwrap();
    assert!(why.contains("turns as it cuts"), "{why}");
}

/// A tool axis the field does not edit (a tilted fixed axis, several joints) stays shown in
/// words; an index, a wrap and a simultaneous axis are edited (rule 7).
#[test]
fn the_axes_the_field_edits() {
    for (axis, edits) in [
        (json!({ "indexed": { "joints": { "A": 10.0 } } }), true),
        (json!({ "wrapped": { "joint": "A" } }), true),
        (json!({ "simultaneous": { "policy": "radial" } }), true),
        (json!({ "fixed": [0, 0, 1] }), true),
        (json!({ "fixed": [0, -1, 0] }), false),
        (
            json!({ "indexed": { "joints": { "A": 10.0, "B": 5.0 } } }),
            false,
        ),
    ] {
        assert_eq!(
            crate::rotary::axis_editable(&json!({ "tool_axis": axis }), "A"),
            edits,
            "{axis}"
        );
    }
}

/// The job tree names a turning tool axis on the operation's row, as it names an index angle.
#[test]
fn the_job_tree_names_a_turning_axis() {
    let h = wrapped_bar(|_| {});
    let row = h.get_by_label("Operation slot").value().unwrap();
    assert!(row.contains("Wrapped around joint A"), "{row}");
}

/// Add rotary: on a setup held on a rotary axis a new rotary finishing starts with the tool
/// pointing at the axis as the part turns (`simultaneous`, `radial`), its stepover and passes
/// in its form and no bottom; it is added with one `op.add`.
#[test]
fn rotary_finishing_is_added_on_a_rotary_setup() {
    let mut h = crate::rotary_tests::bar(|_| {});
    click(&mut h, "Toolpaths");
    click(&mut h, "Add rotary finishing");
    assert!(h.query_by_label("Policy").is_some());
    assert!(h.query_by_label("Passes").is_some());
    assert!(h.query_by_label("Bottom (mm)").is_none());
    type_into(&mut h, "Stepover (mm)", "1");
    type_into(&mut h, "Spindle (rpm)", "18000");
    type_into(&mut h, "Cut feed (mm/min)", "1000");
    type_into(&mut h, "Plunge feed (mm/min)", "300");
    let before = edits(&h).len();
    click(&mut h, "Add the operation");
    assert_eq!(
        edits(&h)[before..],
        ["op.add"],
        "{:?}",
        h.state().problem_lines()
    );
    let ops = setup(&h)["operations"].as_array().unwrap().clone();
    let op = ops.last().unwrap();
    assert_eq!(
        op["kind"]["rotary_finish"]["stepover"],
        json!(1.0),
        "{op:#}"
    );
    assert_eq!(
        op["tool_axis"],
        json!({ "simultaneous": { "policy": "radial" } })
    );
}

/// Rotary roughing's form: its stepover a fraction of the tool, its passes and its step down;
/// both kinds take the allowances and nothing else of the heights.
#[test]
fn rotary_roughing_has_its_levels() {
    let mut h = crate::rotary_tests::bar(|_| {});
    click(&mut h, "Toolpaths");
    click(&mut h, "Add rotary roughing");
    for label in ["Stepover (× Ø)", "Passes", "Step down (mm)", "Policy"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Top (mm)").is_none());
    assert!(h.query_by_label("Entry").is_none());
}

/// Add rotary is shown while the active setup is held on a rotary axis; on the table its
/// kinds have nothing to turn and the group is not drawn.
#[test]
fn add_rotary_is_shown_on_a_rotary_setup_only() {
    let mut h = crate::rotary_tests::bar(|job| {
        let s = &mut job["setups"][0];
        s["workholding"] = json!("table");
        s["clearance"] = json!({ "plane": {} });
        s["operations"] = json!([]);
    });
    click(&mut h, "Toolpaths");
    assert!(h.query_by_label("Add rotary finishing").is_none());
    assert!(h.query_by_label("Add rotary roughing").is_none());
    let mut h = crate::rotary_tests::bar(|_| {});
    click(&mut h, "Toolpaths");
    assert!(h.query_by_label("Add rotary roughing").is_some());
}

/// The 3D view draws a wrapped operation's drawing as the engine lays it on its cylinder
/// (`view.scene`'s `rotary.wrapped[].lines_f32`): decoded, every point at the wrap radius
/// from the axis, held by the view's bounds and drawn with the drawings' lines.
#[test]
fn the_view_draws_the_wrapped_drawing_on_its_cylinder() {
    let mut h = wrapped_bar(|_| {});
    h.run();
    let crate::view3d::ViewState::Ready(l) = h.state().view().state() else {
        panic!("no scene");
    };
    let r = l.rotary.as_ref().unwrap();
    assert_eq!(r.wrapped.len(), 1);
    let (op, lines) = &r.wrapped[0];
    assert_eq!(op, "slot");
    assert!(!lines.is_empty());
    for p in lines.iter().flatten() {
        let radius = f64::from(p[1].hypot(p[2]));
        assert!((radius - 20.0).abs() < 1e-3, "{p:?}");
    }
    // Laid lines of an odd count are refused, never drawn half.
    let mut v = json!({
        "setup": "bar", "frame": "workpiece", "wcs_origin": [0.0, 0.0, 0.0], "parts": [],
        "rotary": { "joint": "A", "axis_point": [0.0, 0.0, 0.0], "axis_dir": [-1.0, 0.0, 0.0],
                    "safe_r": 30.0, "clearance_r": 40.0, "operations": [],
                    "wrapped": [{ "op": "slot", "lines_f32":
                        pathcraft_engine::base64::encode(&[0u8; 36]) }] }
    });
    assert!(crate::view3d::scene::Scene::from_value(&v).is_err());
    v["rotary"]["wrapped"][0]["lines_f32"] = json!(pathcraft_engine::base64::encode(&[0u8; 48]));
    let s = crate::view3d::scene::Scene::from_value(&v).unwrap();
    assert_eq!(s.wrapped_lines().count(), 2);
    // Drawn, and held by the view's bounds.
    crate::view3d::buffers::build(&s).unwrap();
    assert!(s.bounds().is_some());
}

/// M2b.8 on a rotary setup, where the Toolpaths tab has sixteen Add buttons: at 1100 px and
/// up the ribbon keeps its height and its groups stand in one row inside the window (the
/// buttons with or without their texts, whichever fits), Add rotary among them.
#[test]
fn the_toolpaths_tab_of_a_rotary_setup_fits_in_one_row() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::NodeT;
    for size in [[1100.0, 700.0], [1280.0, 800.0], [1920.0, 1080.0]] {
        let mut h = crate::rotary_tests::bar_sized(size, |_| {});
        click(&mut h, "Toolpaths");
        h.run();
        let ribbon = h.state().regions().ribbon;
        assert!(
            (ribbon.height() - crate::theme::size::RIBBON_PANEL).abs() < 0.5,
            "{size:?}: {ribbon:?}"
        );
        let names: Vec<egui::Rect> = ["Add 2D", "Add 3D", "Add rotary", "Add laser"]
            .iter()
            .map(|name| {
                h.query_all_by_label(name)
                    .filter(|n| n.accesskit_node().role() == Role::Label)
                    .map(|n| n.rect())
                    .find(|r| ribbon.contains_rect(*r))
                    .unwrap_or_else(|| panic!("{size:?}: no group {name}"))
            })
            .collect();
        for r in &names {
            assert!(r.right() <= size[0], "{size:?}: a group runs off at {r:?}");
            assert!(
                (r.top() - names[0].top()).abs() < 0.5,
                "{size:?}: {names:?}"
            );
        }
        for (_, label) in crate::ribbon::OP_KINDS {
            let b = h.get_by_label(label).rect();
            assert!(b.right() <= size[0], "{size:?}: {label} at {b:?}");
        }
    }
}
