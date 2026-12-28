//! M2c.3, the stock by its size: the setup's stock editor takes X, Y and Z sizes and where the
//! part sits in the stock, or the part's box plus a margin, and never shows the box's corners;
//! an odd existing box shows its size and stays put; the validator's marks land on the size
//! fields; the work offset is under the origin's Advanced; every apply is one command.

use super::*;
use crate::stock_size::Around;
use crate::view3d::scene::Bounds;

/// The pocket job's drawing in the job frame (moved by 10, 10, 15).
const PLATE: Bounds = Bounds {
    min: [10.0, 10.0, 15.0],
    max: [70.0, 50.0, 15.0],
};

fn stock_box(h: &Harness<'_, Shell>, setup: usize) -> Value {
    h.state().job().unwrap()["setups"][setup]["stock"]["shape"].clone()
}

fn value(h: &Harness<'_, Shell>, label: &str) -> Option<String> {
    h.get_by_label(label).value()
}

/// Adds setup `id` of `size` with the placement `place` (the words of X, Y and Z; `None`
/// leaves the default), aluminium, the origin on the top front left corner.
fn add_setup(h: &mut Harness<'_, Shell>, id: &str, size: [u32; 3], place: Option<[&str; 3]>) {
    click(h, "Job");
    click(h, "Add setup");
    crate::harness::fill_new_setup(&mut Script::new(h), id, size);
    if let Some(place) = place {
        for (label, words) in crate::stock_size::LABELS.iter().zip(place) {
            choose(h, label, words);
        }
    }
    click(h, "Add the setup");
}

/// Sizes and a placement give the box's corners exactly, in the job frame around the part;
/// each new setup is one `job.edit`. The pocket job's own stock (80 × 60 × 15 mm, the default
/// placement) is the corpus box from 0, 0, 0 to 80, 60, 15 (`build_pocket_job`).
#[test]
fn sizes_and_a_placement_give_the_box_exactly() {
    let mut h = pocket_job();
    assert_eq!(
        stock_box(&h, 0),
        json!({ "box": { "min": [0.0, 0.0, 0.0], "max": [80.0, 60.0, 15.0] } })
    );
    // The default: centred in X and Y, the part's top on the stock's top.
    let sent = edits_sent(&h);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    assert_eq!(value(&h, "Part in stock X").as_deref(), Some("Centred"));
    assert_eq!(value(&h, "Part in stock Y").as_deref(), Some("Centred"));
    assert_eq!(value(&h, "Part in stock Z").as_deref(), Some("Top face"));
    // The corners are never shown.
    for l in ["Stock min (mm) x", "Stock max (mm) x"] {
        assert!(!shown(&h, l), "{l}");
    }
    h.get_by_label_contains("Placed against the part's box, 60 × 40 × 0 mm");
    click(&mut h, "Close new setup");
    add_setup(&mut h, "centred", [100, 80, 20], None);
    assert_eq!(edits_sent(&h), sent + 1, "{:?}", h.state().problem_lines());
    assert_eq!(
        stock_box(&h, 1),
        json!({ "box": { "min": [-10.0, -10.0, -5.0], "max": [90.0, 70.0, 15.0] } })
    );
    // The part on the stock's left, back and bottom sides.
    add_setup(
        &mut h,
        "corner",
        [100, 80, 20],
        Some(["Left side", "Back side", "Bottom face"]),
    );
    assert_eq!(edits_sent(&h), sent + 2, "{:?}", h.state().problem_lines());
    assert_eq!(
        stock_box(&h, 2),
        json!({ "box": { "min": [10.0, -30.0, 15.0], "max": [110.0, 50.0, 35.0] } })
    );
    // An existing setup: a new size along one axis is one job.edit, one undo step, which
    // moves only that axis.
    let undo = |h: &Harness<'_, Shell>| h.state().ws.job.as_ref().unwrap().undo.len();
    let steps = undo(&h);
    click(&mut h, "Setup corner");
    type_into(&mut h, "Stock size (mm) y", "90");
    click(&mut h, "Apply setup");
    assert_eq!(edits_sent(&h), sent + 3, "{:?}", h.state().problem_lines());
    assert_eq!(
        stock_box(&h, 2),
        json!({ "box": { "min": [10.0, -40.0, 15.0], "max": [110.0, 50.0, 35.0] } })
    );
    assert_eq!(undo(&h), steps + 1);
}

/// *Fit to part* on a drawing (M2h.7, M2l.5): the pocket job's plate has no thickness, so one
/// margin fills X and Y from its outline plus the margin on every side, the drawing centred
/// in them; Z keeps the thickness typed and the drawing lies on the stock's top face. The job
/// gets the box it gives; the margin stays once the setup is added; the stock is drawn in the
/// 3D view while the form is edited. *Part plus margins* is no longer offered for a new setup.
#[test]
fn fit_to_part_on_a_drawing_fills_x_and_y_and_keeps_the_thickness() {
    let mut h = pocket_job();
    let sent = edits_sent(&h);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    type_into(&mut h, "Setup name", "fitted");
    // The shape chooser offers the box and the cylinder, no longer the part plus margins.
    let role = egui::accesskit::Role::ComboBox;
    h.get_by_role_and_label(role, "Stock").click();
    h.run();
    assert!(h.query_by_label("Part plus margins").is_none());
    h.get_by_label("Size").click();
    h.run();
    type_into(&mut h, "Stock size (mm) z", "12");
    // Centred in Z first: Fit to part puts the drawing on the top face again.
    choose(&mut h, "Part in stock Z", "Centred");
    type_into(&mut h, "Fit margin (mm)", "7");
    click(&mut h, "Fit to part");
    // The plate's outline is 60 × 40 mm.
    for (axis, size) in [("x", "74"), ("y", "54"), ("z", "12")] {
        let label = format!("Stock size (mm) {axis}");
        assert_eq!(value(&h, &label).as_deref(), Some(size), "{axis}");
    }
    let [x, y, z] = crate::stock_size::LABELS;
    assert_eq!(value(&h, x).as_deref(), Some("Centred"));
    assert_eq!(value(&h, y).as_deref(), Some("Centred"));
    assert_eq!(value(&h, z).as_deref(), Some("Top face"));
    // Drawn while edited: the box the fields give, in the scene's frame.
    let o = h.state().scene_origin().unwrap();
    let drawn = h
        .state()
        .view
        .draft_stock()
        .expect("the stock as edited is drawn");
    let job_frame = |p: [f64; 3]| [0, 1, 2].map(|k| p[k] + o[k]);
    assert_eq!(job_frame(drawn.min), [3.0, 3.0, 3.0]);
    assert_eq!(job_frame(drawn.max), [77.0, 57.0, 15.0]);
    choose(&mut h, "Material", "Aluminium");
    click(&mut h, "Origin: top front left corner");
    click(&mut h, "Add the setup");
    assert_eq!(edits_sent(&h), sent + 1, "{:?}", h.state().problem_lines());
    assert_eq!(
        stock_box(&h, 1),
        json!({ "box": { "min": [3.0, 3.0, 3.0], "max": [77.0, 57.0, 15.0] } })
    );
    // The setup's own editor: the margin is kept, and the stock it holds is drawn as the
    // stock, with no outline over it.
    assert_eq!(value(&h, "Fit margin (mm)").as_deref(), Some("7"));
    assert_eq!(h.state().view.draft_stock(), None);
    // A new size is outlined until it is applied.
    type_into(&mut h, "Stock size (mm) x", "80");
    assert!(h.state().view.draft_stock().is_some());
    click(&mut h, "Apply setup");
    assert_eq!(h.state().view.draft_stock(), None);
    // A negative margin is the margin's error, and the sizes stay as they are.
    type_into(&mut h, "Fit margin (mm)", "-1");
    click(&mut h, "Fit to part");
    h.get_by_label_contains("a number, 0 or more");
    assert_eq!(value(&h, "Stock size (mm) x").as_deref(), Some("80"));
    // Nothing is drawn once no setup's editor is shown.
    click(&mut h, "Job");
    assert_eq!(h.state().view.draft_stock(), None);
}

/// *Fit to part* on a part with thickness (M2h.7): one margin fills X, Y and Z from the part's
/// box plus the margin on every side, the part centred along each axis.
#[test]
fn fit_to_part_on_a_solid_fills_every_size() {
    let mut h = super::solid_job();
    click(&mut h, "Properties of top");
    let crate::stock_size::Around::Part(b) = h.state().stock_around(None) else {
        panic!("the block's box is known");
    };
    assert!(b.max[2] > b.min[2]);
    type_into(&mut h, "Fit margin (mm)", "2");
    click(&mut h, "Fit to part");
    for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
        let label = format!("Stock size (mm) {axis}");
        let size = crate::stock_size::size_text(b.max[i] - b.min[i] + 4.0);
        assert_eq!(value(&h, &label), Some(size), "{axis}");
    }
    for l in crate::stock_size::LABELS {
        assert_eq!(value(&h, l).as_deref(), Some("Centred"), "{l}");
    }
}

/// A setup whose file has the part plus margins (`from_part`) still opens with it, its part
/// and margin shown, and keeps it when applied: the shape is offered to it, and to no other.
#[test]
fn a_part_plus_margins_stock_from_a_file_is_kept() {
    let mut h = pocket_job();
    let from_part = json!({ "from_part": { "part": "plate", "offset": 3.0 } });
    h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/setups/0/stock/shape", "value": from_part }] }),
    );
    h.run();
    click(&mut h, "Properties of top");
    assert_eq!(value(&h, "Margin (mm)").as_deref(), Some("3"));
    assert!(!shown(&h, "Stock size (mm) x"));
    type_into(&mut h, "Margin (mm)", "4");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(
        stock_box(&h, 0),
        json!({ "from_part": { "part": "plate", "offset": 4.0 } })
    );
}

/// An existing box that matches no placement opens with its size and a custom placement, and
/// stays where it is: exactly, while its size and placement are left alone; a new size grows
/// it from its low side; a placement chosen places it.
#[test]
fn an_odd_box_shows_its_size_and_stays_put() {
    let mut h = pocket_job();
    let odd = json!({ "box": { "min": [1.5, -2.0, 0.25], "max": [81.5, 59.0, 15.25] } });
    h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/setups/0/stock/shape", "value": odd }] }),
    );
    h.run();
    assert_eq!(stock_box(&h, 0), odd);
    click(&mut h, "Properties of top");
    for (axis, size) in [("x", "80"), ("y", "61"), ("z", "15")] {
        let label = format!("Stock size (mm) {axis}");
        assert_eq!(value(&h, &label).as_deref(), Some(size), "{axis}");
    }
    for l in crate::stock_size::LABELS {
        assert_eq!(
            value(&h, l).as_deref(),
            Some("Custom (stays where it is)"),
            "{l}"
        );
    }
    // Another field changed: the box is sent as it was, number for number.
    let sent = edits_sent(&h);
    choose(&mut h, "Material", "Circuit board (PCB)");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(edits_sent(&h), sent + 1);
    assert_eq!(stock_box(&h, 0), odd);
    // A new size along Z: the bottom stays, the rest too.
    type_into(&mut h, "Stock size (mm) z", "20");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(
        stock_box(&h, 0),
        json!({ "box": { "min": [1.5, -2.0, 0.25], "max": [81.5, 59.0, 20.25] } })
    );
    // A placement chosen: the part on the stock's left side.
    choose(&mut h, "Part in stock X", "Left side");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(
        stock_box(&h, 0)["box"]["min"],
        json!([10.0, -2.0, 0.25]),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(stock_box(&h, 0)["box"]["max"], json!([90.0, 59.0, 20.25]));
    assert_eq!(edits_sent(&h), sent + 3);
}

/// A problem the validator finds at a corner of the box marks the size of its axis: a number
/// of `max` or `min` its own axis, the whole corner the axis whose size is not above 0, said as
/// a size. Nothing is sent; the Messages tab lists the validator's problem, linked to the field.
#[test]
fn the_validators_marks_land_on_the_size_fields() {
    let setup = json!({
        "id": "top",
        "stock": {
            "shape": { "box": { "min": [0, 0, 0], "max": [80, 60, 15] } },
            "material": "aluminium",
        },
        "wcs": { "register": "G54", "origin": "stock_top_center" },
        "operations": [],
    });
    let fields = setup_fields(&["plate".to_owned()], &Around::Part(PLATE));
    let mut form = Form::load(&fields, &setup);
    let size = |i: usize| format!("/stock/shape/box/size/{i}");
    assert_eq!(
        form.field_key("/stock/shape/box/max/0").as_deref(),
        Some(size(0).as_str())
    );
    assert_eq!(
        form.field_key("/stock/shape/box/min/2").as_deref(),
        Some(size(2).as_str())
    );
    assert_eq!(
        form.field_key("/stock/shape/box/max").as_deref(),
        Some(size(0).as_str())
    );
    // Through a setup's pointer in the job, as the editors take it.
    let rel = super::super::inside("/setups/0/stock/shape/box/max/0", "/setups/0");
    assert_eq!(rel.and_then(|r| form.field_key(r)), Some(size(0)));
    form.values.insert(size(1), "0".into());
    assert_eq!(
        form.field_key("/stock/shape/box/max").as_deref(),
        Some(size(1).as_str())
    );
    assert_eq!(
        form.mark_text(
            "/stock/shape/box/max",
            "[80.0, 10.0, 15.0] is not above min"
        ),
        "must be above 0 mm"
    );
    // Elsewhere the validator's words stay.
    assert_eq!(form.mark_text("/stock/material", "no"), "no");
    assert!(form.mark(&fields, "/stock/shape/box/max", "is not above min"));
    assert_eq!(form.errors[&size(1)], "must be above 0 mm");
    assert_eq!(
        form.problems,
        [(size(1), "Stock size (mm): must be above 0 mm".to_owned())]
    );

    // In the editor: on leaving the field, before anything is applied, and on Apply.
    let mut h = pocket_job();
    let before = h.state().job().cloned();
    let sent = edits_sent(&h);
    click(&mut h, "Stock of top");
    type_into(&mut h, "Stock size (mm) z", "-1");
    click(&mut h, "Stock size (mm) x");
    assert_eq!(
        h.state().ws.forms["setup:top"].errors,
        BTreeMap::from([(size(2), "must be above 0 mm".to_owned())])
    );
    type_into(&mut h, "Stock size (mm) z", "15");
    // Left, its problem gone: the rows under it move up before the next is clicked.
    Script::new(&mut h).leave();
    type_into(&mut h, "Stock size (mm) y", "0");
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(edits_sent(&h), sent, "nothing was sent");
    assert_eq!(h.state().job().cloned(), before);
    let form = h.state().ws.forms.get("setup:top").unwrap();
    assert_eq!(
        form.errors,
        BTreeMap::from([(size(1), "must be above 0 mm".to_owned())])
    );
    h.get_by_label("⚠ must be above 0 mm");
    let linked = h
        .state()
        .messages()
        .current()
        .iter()
        .filter(|m| m.part_of.is_some())
        .filter_map(|m| m.field.clone())
        .collect::<Vec<_>>();
    // Linked by the validator's pointer, which locates the same field.
    assert_eq!(
        linked,
        [("setup:top".to_owned(), "/stock/shape/box/max".to_owned())]
    );
}

/// The part's box not known (the view being updated): a box left alone stays, its placement
/// is worked out once the box is known, and a size that needs the box is an error on the
/// placement's field. Without a part in the job, a new stock starts at the job frame's zero.
#[test]
fn a_placement_waits_for_the_parts_box() {
    let setup = json!({
        "id": "top",
        "stock": {
            "shape": { "box": { "min": [0, 0, 0], "max": [80, 60, 15] } },
            "material": "aluminium",
        },
        "wcs": { "register": "G54", "origin": "stock_top_center" },
        "operations": [],
    });
    let unknown = Around::Unknown("the 3D view is being updated".into());
    let fields = setup_fields(&[], &unknown);
    let mut form = Form::load(&fields, &setup);
    let at = |i: usize| format!("/stock/shape/box/at/{i}");
    assert_eq!(form.values[&at(0)], "");
    // Left alone: the same box.
    let built = form.build(&fields).unwrap();
    assert_eq!(built["stock"], setup["stock"]);
    // A new size needs the placement, which needs the box.
    form.values
        .insert("/stock/shape/box/size/0".into(), "90".into());
    assert!(form.build(&fields).is_none());
    assert_eq!(
        form.errors[&at(0)],
        "the part's box is not known: the 3D view is being updated"
    );
    assert_eq!(
        form.problems[0].1.split(':').next(),
        Some("Part in stock X")
    );
    // Once it is known, the placement is worked out as loaded, and the size applies.
    let known = setup_fields(&[], &Around::Part(PLATE));
    let built = form.build(&known).unwrap();
    assert_eq!(form.values[&at(0)], "centre");
    assert!(!form.touched(&at(0)));
    assert_eq!(
        built["stock"]["shape"]["box"],
        json!({ "min": [-5.0, 0, 0], "max": [85.0, 60, 15] })
    );

    // No part: the new stock from the job frame's zero, no placement to choose.
    let empty = json!({ "id": "new", "stock": { "shape": { "box": {} } } });
    let none = setup_fields(&[], &Around::NoPart);
    let mut form = Form::load(&none, &empty);
    for (i, s) in ["30", "20", "10"].into_iter().enumerate() {
        form.values
            .insert(format!("/stock/shape/box/size/{i}"), s.into());
    }
    let built = form.build_all(&none);
    assert_eq!(
        built["stock"]["shape"]["box"],
        json!({ "min": [0.0, 0.0, 0.0], "max": [30.0, 20.0, 10.0] })
    );
}

/// The work offset register is the origin's, under its own Advanced, G54 for a new setup.
#[test]
fn the_work_offset_is_under_the_origin() {
    let fields = setup_fields(&["plate".to_owned()], &Around::NoPart);
    let origin = fields
        .iter()
        .find(|f| f.label == "Origin")
        .expect("an Origin section");
    let mut under = Vec::new();
    walk(std::slice::from_ref(origin), false, &mut |f, adv| {
        under.push((f.label.clone(), adv));
    });
    assert!(under.contains(&("Coordinate origin".to_owned(), false)));
    assert!(under.contains(&("Work offset".to_owned(), true)));
    // Not in the stock's section.
    let stock = fields
        .iter()
        .find(|f| f.label == "Stock and material")
        .unwrap();
    walk(std::slice::from_ref(stock), false, &mut |f, _| {
        assert_ne!(f.label, "Work offset");
    });

    let mut h = pocket_job();
    click(&mut h, "Origin of top");
    assert!(!shown(&h, "Work offset"));
    click(&mut h, "Advanced origin fields");
    assert_eq!(value(&h, "Work offset").as_deref(), Some("G54 (default)"));
    add_setup(&mut h, "second", [80, 60, 15], None);
    assert_eq!(
        h.state().job().unwrap()["setups"][1]["wcs"]["register"],
        "G54"
    );
}

/// The cylinder in the setup form (M2h.6): an axis from X, Y and Z, a diameter and a length,
/// never the format's vector, centre or radius. Until round stock can be planned (D117) the
/// job refuses it with today's reason, and nothing is sent.
#[test]
fn a_cylinder_is_given_by_axis_diameter_and_length_and_refused_for_now() {
    let mut h = pocket_job();
    let sent = edits_sent(&h);
    click(&mut h, "Job");
    click(&mut h, "Add setup");
    type_into(&mut h, "Setup name", "round");
    Script::new(&mut h).choose_combo("Stock", "Cylinder");
    for l in [
        "Cylinder centre (mm) x",
        "Cylinder radius (mm)",
        "Stock size (mm) x",
    ] {
        assert!(!shown(&h, l), "{l}");
    }
    choose(&mut h, crate::form::CYLINDER_AXIS, "Along X");
    type_into(&mut h, "Cylinder size (mm) diameter", "30");
    type_into(&mut h, "Cylinder size (mm) length", "90");
    h.get_by_label_contains("Placed against the part's box");
    choose(&mut h, "Material", "Aluminium");
    click(&mut h, "Origin: top front left corner");
    click(&mut h, "Add the setup");
    assert_eq!(edits_sent(&h), sent);
    let problems = h.state().problem_lines().join("\n");
    assert!(problems.contains("rotary workholding"), "{problems}");
}
