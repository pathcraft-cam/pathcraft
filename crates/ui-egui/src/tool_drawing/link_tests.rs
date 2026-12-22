//! Tests of the tool drawing in the job tool's inspector (M2i.4), driven as a user drives it:
//! the drawing follows the form before Apply, and a field and its dimension light up together.

use super::widget;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use egui::accesskit::Toggled;

const FORM: &str = "tool:flat6";

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

/// A job with a part and the tool flat6, nothing selected.
fn job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    Script::new(&mut h).click("Job");
    h
}

/// The job's tool flat6 open in the inspector.
fn tool_editor() -> Harness<'static, Shell> {
    let mut h = job();
    Script::new(&mut h).click("Tool flat6");
    h
}

fn lit(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
}

fn hover(h: &mut Harness<'_, Shell>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    h.hover_at(at);
    h.run();
}

#[test]
fn the_inspector_draws_the_jobs_tool() {
    let h = tool_editor();
    let picture = h.get_by_label(widget::PICTURE).rect();
    // Above the form's first field, as wide as the fields.
    assert!(picture.bottom() <= h.get_by_label("Tool name").rect().top());
    assert!(picture.width() > 250.0, "{picture:?}");
    let tool = &h.state().job().unwrap()["tools"][0]["tool"];
    let mm = |name: &str| crate::units::Units::Mm.len(tool[name].as_f64().unwrap());
    h.get_by_label(&format!(
        "Dimension: Cutter diameter {}",
        crate::units::Units::Mm.len(tool["cutter"]["d"].as_f64().unwrap())
    ));
    h.get_by_label(&format!("Dimension: Flute length {}", mm("flute_length")));
    h.get_by_label(&format!("Dimension: Shank diameter {}", mm("shank_d")));
    h.get_by_label(&format!("Dimension: Stickout {}", mm("stickout")));
}

#[test]
fn the_drawing_follows_the_form_before_apply() {
    let mut h = tool_editor();
    let before = h.state().job().cloned();
    Script::new(&mut h).type_into("Cutter diameter (mm)", "8");
    h.get_by_label("Dimension: Cutter diameter 8 mm");
    assert_eq!(h.state().job().cloned(), before, "nothing is applied");
    // Another kind's fields: no drawing until they read, then its dimensions.
    Script::new(&mut h).choose("Cutter", "V-bit");
    h.get_by_label("No drawing: Included angle is not filled in");
    assert!(h.query_by_label(widget::PICTURE).is_none());
    Script::new(&mut h).type_into("Included angle (deg)", "60");
    Script::new(&mut h).type_into("Tip diameter (mm)", "0.5");
    h.get_by_label("Dimension: Included angle 60°");
    h.get_by_label("Dimension: Tip diameter 0.5 mm");
    // A value that does not read, and one that is no shape.
    Script::new(&mut h).type_into("Flute length (mm)", "long");
    h.get_by_label("No drawing: Flute length cannot be used as it is (see the field)");
    Script::new(&mut h).type_into("Flute length (mm)", "0");
    h.get_by_label("No drawing: Flute length must be a number above 0");
    Script::new(&mut h).type_into("Flute length (mm)", "12");
    h.get_by_label("Dimension: Flute length 12 mm");
    assert_eq!(h.state().job().cloned(), before, "nothing is applied");
}

#[test]
fn a_value_the_drawing_does_not_show_may_be_missing() {
    let mut h = tool_editor();
    Script::new(&mut h).type_into("Tool number (T)", "");
    Script::new(&mut h).type_into("Gauge length (mm)", "");
    Script::new(&mut h).type_into("Flutes", "");
    h.get_by_label(widget::PICTURE);
    h.get_by_label_contains("Dimension: Stickout");
}

#[test]
fn a_field_under_the_pointer_lights_its_dimension() {
    let mut h = tool_editor();
    let flute_name = "Dimension: Flute length 20 mm";
    let stickout_name = "Dimension: Stickout 30 mm";
    let flute = h.get_by_label(flute_name).rect();
    assert!(!lit(&h, flute_name));
    hover(&mut h, "Flute length (mm)");
    assert_eq!(h.state().form_link(FORM).1, Some("/tool/flute_length"));
    assert!(lit(&h, flute_name));
    assert!(!lit(&h, stickout_name));
    // The picture did not move for it.
    assert_eq!(h.get_by_label(flute_name).rect(), flute);
    hover(&mut h, "Stickout (mm)");
    assert!(lit(&h, stickout_name));
    assert!(!lit(&h, flute_name));
    // A field of the cutter's kind.
    hover(&mut h, "Cutter diameter (mm)");
    assert_eq!(h.state().form_link(FORM).1, Some("/tool/cutter/d"));
    assert!(lit(&h, "Dimension: Cutter diameter 6 mm"));
    // A field with no dimension lights none.
    hover(&mut h, "Flutes");
    assert_eq!(h.state().form_link(FORM).1, Some("/tool/flutes"));
    for name in [flute_name, stickout_name, "Dimension: Cutter diameter 6 mm"] {
        assert!(!lit(&h, name), "{name}");
    }
}

#[test]
fn the_field_being_typed_in_lights_its_dimension() {
    let mut h = tool_editor();
    Script::new(&mut h).type_into("Stickout (mm)", "40");
    // The pointer away from every field: the focus counts.
    let away = h.get_by_label(widget::PICTURE).rect().left_top() + egui::vec2(4.0, 4.0);
    h.hover_at(away);
    h.run();
    assert_eq!(h.state().form_link(FORM).1, Some("/tool/stickout"));
    assert!(lit(&h, "Dimension: Stickout 40 mm"));
    // The pointer on another field wins over the focus.
    hover(&mut h, "Shank diameter (mm)");
    assert_eq!(h.state().form_link(FORM).1, Some("/tool/shank_d"));
    assert!(!lit(&h, "Dimension: Stickout 40 mm"));
}

#[test]
fn a_dimension_under_the_pointer_lights_its_field() {
    let mut h = tool_editor();
    assert_eq!(h.state().form_link(FORM).0, None);
    let label = "Dimension: Shank diameter 6 mm";
    hover(&mut h, label);
    assert_eq!(h.state().form_link(FORM).0, Some("/tool/shank_d"));
    assert!(lit(&h, label));
    let label = "Dimension: Cutter diameter 6 mm";
    hover(&mut h, label);
    assert_eq!(h.state().form_link(FORM).0, Some("/tool/cutter/d"));
    // Off the picture: no field is lit.
    hover(&mut h, "Flutes");
    assert_eq!(h.state().form_link(FORM).0, None);
}

#[test]
fn a_new_tool_has_no_drawing_until_its_values_are_typed() {
    let mut h = job();
    Script::new(&mut h).click("Add tool");
    h.get_by_label("No drawing: Cutter diameter is not filled in");
    for (field, value) in [
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "10"),
        ("Shank diameter (mm)", "3.175"),
        ("Stickout (mm)", "18"),
    ] {
        assert!(
            h.query_by_label(widget::PICTURE).is_none(),
            "before {field}"
        );
        Script::new(&mut h).type_into(field, value);
    }
    h.get_by_label(widget::PICTURE);
    h.get_by_label("Dimension: Shank diameter 3.175 mm");
}

/// The filled rectangles of `shapes` in `fill`.
fn filled(shapes: &[egui::Shape], fill: egui::Color32, out: &mut Vec<egui::Rect>) {
    for s in shapes {
        match s {
            egui::Shape::Vec(v) => filled(v, fill, out),
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
            _ => {}
        }
    }
}

#[test]
fn the_lit_field_is_painted_behind_its_row_and_no_other() {
    let fields = crate::editors::tool_fields();
    let source = serde_json::json!({
        "id": "flat6",
        "tool": {
            "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6.0 },
            "flute_length": 20.0, "shank_d": 6.0, "stickout": 30.0, "gauge_length": 70.0,
            "flutes": 2, "center_cutting": true
        }
    });
    let rows = |lit: Option<&str>| -> Vec<egui::Rect> {
        let mut form = crate::form::Form::load(&fields, &source);
        form.lit = lit.map(str::to_owned);
        let ctx = egui::Context::default();
        crate::apply_style(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 900.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| form.ui(ui, "t", &fields));
        out.textures_delta.clear();
        let shapes: Vec<egui::Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
        let mut found = Vec::new();
        filled(&shapes, crate::theme::color::SELECTION, &mut found);
        found
    };
    assert_eq!(rows(None), []);
    assert_eq!(rows(Some("/tool/gauge")), [], "a key of no field");
    let flute = rows(Some("/tool/flute_length"));
    let stickout = rows(Some("/tool/stickout"));
    let [f] = flute.as_slice() else {
        panic!("{flute:?}");
    };
    let [s] = stickout.as_slice() else {
        panic!("{stickout:?}");
    };
    // One row each, as wide as the form, the stickout's two rows under the flute length's.
    assert!(
        f.width() > 300.0 && (18.0..40.0).contains(&f.height()),
        "{f:?}"
    );
    assert!(
        s.top() > f.bottom() && s.height() == f.height(),
        "{f:?} {s:?}"
    );
    // The cutter's diameter, a field of the chosen kind.
    assert_eq!(rows(Some("/tool/cutter/d")).len(), 1);
}

/// A value typed while the drawing changes its shape under the pointer's field (a note comes,
/// the picture goes) keeps the keyboard focus: the drawing's widgets have an id scope of their
/// own, so the fields after it keep their ids.
#[test]
fn typing_keeps_the_focus_while_the_drawing_gains_a_note_or_goes() {
    let mut h = tool_editor();
    // A stickout shorter than the flutes: the drawing gains a note.
    Script::new(&mut h).type_into("Stickout (mm)", "5");
    h.get_by_label("The stickout is shorter than the flute length: the shank is not drawn");
    // Typed over in one go: emptied (the picture goes), then the new value.
    Script::new(&mut h).type_into("Stickout (mm)", "7");
    assert_eq!(
        h.get_by_label("Stickout (mm)").value().as_deref(),
        Some("7")
    );
    assert!(h.get_by_label("Stickout (mm)").is_focused());
    Script::new(&mut h).type_into("Stickout (mm)", "30");
    assert_eq!(
        h.get_by_label("Stickout (mm)").value().as_deref(),
        Some("30")
    );
    h.get_by_label("Dimension: Stickout 30 mm");
}
