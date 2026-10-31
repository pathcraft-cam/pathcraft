//! Sections, hints and tooltips of a form (M2b.1): grouping fields changes how they are drawn,
//! never what the form reads or writes.

use super::*;
use crate::harness::Harness;
use crate::harness::Queryable;
use serde_json::json;

fn fields() -> Vec<Field> {
    vec![
        Field::section(
            "Feeds and speeds",
            vec![
                Field::req("Cut feed (mm/min)", "/feeds/cut")
                    .hint("How fast the tool moves while it cuts")
                    .tooltip("The feed of every cutting move"),
                Field::num("Ramp feed (mm/min)", "/feeds/ramp"),
            ],
        ),
        Field::advanced(vec![Field::num("Lead feed (mm/min)", "/feeds/lead")]),
    ]
}

#[test]
fn sections_add_no_level_to_the_value() {
    let f = fields();
    let v = json!({ "feeds": { "cut": 1000.0, "lead": 300.0 }, "keep": true });
    let mut form = Form::load(&f, &v);
    assert_eq!(form.values["/feeds/cut"], "1000");
    assert_eq!(form.values["/feeds/lead"], "300");
    assert_eq!(form.values["/feeds/ramp"], "");
    assert_eq!(form.build(&f), Some(v));
    form.values.insert("/feeds/lead".into(), "x".into());
    assert_eq!(form.build(&f), None);
    assert_eq!(form.errors["/feeds/lead"], "not a number: x");
    assert_eq!(form.problems, ["Lead feed (mm/min): not a number: x"]);
}

struct State {
    form: Form,
    fields: Vec<Field>,
}

fn harness(form: Form) -> Harness<'static, State> {
    let state = State {
        form,
        fields: fields(),
    };
    let mut h = Harness::builder()
        .with_size([380.0, 600.0])
        .build_ui_state(|ui, s: &mut State| s.form.ui(ui, "t", &s.fields), state);
    crate::apply_style(&h.ctx);
    h.run();
    h
}

#[test]
fn fields_show_in_their_groups_with_label_unit_and_hint() {
    let f = fields();
    let mut h = harness(Form::load(&f, &json!({ "feeds": { "cut": 1000 } })));
    h.get_by_label("Feeds and speeds");
    // The unit is shown after the field, and stays part of the field's label.
    assert_eq!(h.get_all_by_label("mm/min").count(), 2);
    h.get_by_label("How fast the tool moves while it cuts");
    let field = h.get_by_label("Cut feed (mm/min)");
    assert_eq!(field.value().as_deref(), Some("1000"));
    // Advanced starts collapsed.
    assert!(h.query_by_label("Lead feed (mm/min)").is_none());
    h.get_by_label("Advanced").click();
    h.run();
    h.get_by_label("Lead feed (mm/min)").click();
    h.run();
    h.get_by_label("Lead feed (mm/min)").type_text("250");
    h.run();
    assert_eq!(h.state().form.values["/feeds/lead"], "250");
}

#[test]
fn an_error_in_a_collapsed_section_opens_it() {
    let f = fields();
    let mut form = Form::load(&f, &json!({ "feeds": { "cut": 1000, "lead": 1 } }));
    form.values.insert("/feeds/lead".into(), "inf".into());
    assert_eq!(form.build(&f), None);
    let h = harness(form);
    h.get_by_label("Lead feed (mm/min)");
    h.get_by_label("⚠ not a finite number: inf");
}
