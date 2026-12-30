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
    assert_eq!(
        form.problems,
        [(
            "/feeds/lead".to_owned(),
            "Lead feed (mm/min): not a number: x".to_owned()
        )]
    );
}

struct State {
    form: Form,
    fields: Vec<Field>,
}

fn harness(form: Form) -> Harness<'static, State> {
    harness_with(form, fields())
}

fn harness_with(form: Form, fields: Vec<Field>) -> Harness<'static, State> {
    let state = State { form, fields };
    let mut h = Harness::builder()
        .with_size([380.0, 600.0])
        .build_ui_state(|ui, s: &mut State| s.form.ui(ui, "t", &s.fields), state);
    crate::apply_style(&h.ctx);
    h.run();
    h
}

/// M2d.3: a field's hint is no line under it but the first paragraph of its label's tooltip,
/// before the longer tooltip, and the field's accessibility description.
#[test]
fn fields_show_in_their_groups_with_label_unit_and_hint() {
    const HINT: &str = "How fast the tool moves while it cuts";
    let f = fields();
    let mut h = harness(Form::load(&f, &json!({ "feeds": { "cut": 1000 } })));
    h.get_by_label("Feeds and speeds");
    // The unit is shown after the field, and stays part of the field's label.
    assert_eq!(h.get_all_by_label("mm/min").count(), 2);
    assert!(h.query_by_label(HINT).is_none(), "the hint under the field");
    assert_eq!(crate::harness::description(&h, "Cut feed (mm/min)"), HINT);
    // On hovering the label (left of the field): the hint, then the tooltip.
    let field = h.get_by_label("Cut feed (mm/min)").rect();
    h.hover_at(egui::pos2(field.left() - 40.0, field.center().y));
    h.run();
    h.get_by_label(&format!("{HINT}\n\nThe feed of every cutting move"));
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

/// The item fields of a one-field list form.
fn item_fields(f: &[Field]) -> Vec<Field> {
    match f.first().map(|x| &x.kind) {
        Some(Kind::List { fields, .. }) => fields.clone(),
        _ => Vec::new(),
    }
}

/// A list's items are added and removed in the form; each keeps what the form does not show of
/// it, also when an item before it is removed; no items leave the value out.
#[test]
fn lists_add_and_remove_items() {
    let f = vec![Field::new(
        "Presets",
        "/presets",
        Kind::List {
            item: "preset".into(),
            fields: vec![Field::req("Rpm (rpm)", "/rpm")],
        },
    )];
    let v = json!({ "presets": [
        { "rpm": 1.0, "keep": "a" }, { "rpm": 2.0, "keep": "b" }, { "rpm": 3.0, "keep": "c" }
    ] });
    let mut form = Form::load(&f, &v);
    assert_eq!(form.build(&f), Some(v.clone()));
    form.remove_item("/presets", 1);
    form.add_item("/presets", &item_fields(&f));
    form.values.insert("/presets/2/rpm".into(), "4".into());
    assert_eq!(
        form.build(&f),
        Some(json!({ "presets": [
            { "rpm": 1.0, "keep": "a" }, { "rpm": 3.0, "keep": "c" }, { "rpm": 4.0 }
        ] }))
    );
    // A new item's empty required field is an error at its own key.
    form.values.insert("/presets/2/rpm".into(), String::new());
    assert_eq!(form.build(&f), None);
    assert_eq!(form.errors["/presets/2/rpm"], "required");
    assert_eq!(
        form.field_key("/presets/2/rpm").as_deref(),
        Some("/presets/2/rpm")
    );
    for i in (0..3).rev() {
        form.remove_item("/presets", i);
    }
    assert_eq!(form.build(&f), Some(json!({})));
}

/// Two fields edit different columns of one matrix; left at the identity where the value had
/// none, it stays absent.
#[test]
fn matrix_fields_edit_their_own_columns() {
    let m = |label: &str, cols: std::ops::Range<usize>| {
        Field::new(
            label,
            "/t",
            Kind::Matrix {
                rows: 3,
                width: 4,
                cols,
            },
        )
    };
    let f = vec![m("Position (mm)", 3..4), m("Turn", 0..3)];
    let mut form = Form::load(&f, &json!({}));
    assert_eq!(form.values["/t/0/0"], "1");
    assert_eq!(form.values["/t/2/3"], "0");
    assert_eq!(form.build(&f), Some(json!({})));
    form.values.insert("/t/0/3".into(), "10".into());
    form.values.insert("/t/1/1".into(), "-1".into());
    assert_eq!(
        form.build(&f),
        Some(json!({ "t": [[1.0, 0.0, 0.0, 10.0], [0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }))
    );
    // An error in one column belongs to its field only.
    form.values.insert("/t/2/0".into(), "x".into());
    assert_eq!(form.build(&f), None);
    assert!(!form.has_error(&f[0], ""));
    assert!(form.has_error(&f[1], ""));
}

/// A problem the validator reports is marked at the field that shows its pointer: the field
/// itself, the choice of a variant, the first part of a point, or the closest field above.
#[test]
fn validator_problems_are_marked_at_their_fields() {
    let f = vec![
        Field::section(
            "S",
            vec![
                Field::req("Cut feed (mm/min)", "/feeds/cut"),
                Field::new(
                    "Corner (mm)",
                    "/corner",
                    Kind::Nums {
                        n: 3,
                        required: true,
                    },
                ),
            ],
        ),
        Field::advanced(vec![Field::new(
            "Hold",
            "/hold",
            Kind::Variant {
                absent: Absent::First,
                variants: vec![Variant::unit("table"), Variant::unit("rotary")],
            },
        )]),
    ];
    let v = json!({ "feeds": { "cut": 1 }, "corner": [0, 0, 0] });
    let mut form = Form::load(&f, &v);
    assert!(form.mark(&f, "/feeds/cut", "too fast"));
    assert!(form.mark(&f, "/feeds/cut", "above max_cut"));
    assert!(form.mark(&f, "/corner", "not above min"));
    assert!(form.mark(&f, "/hold/rotary", "unsupported_axis_mode: rotary"));
    assert!(!form.mark(&f, "/elsewhere", "x"));
    assert_eq!(form.errors["/feeds/cut"], "too fast; above max_cut");
    assert_eq!(form.errors["/corner/0"], "not above min");
    assert_eq!(form.errors["/hold#"], "unsupported_axis_mode: rotary");
    assert_eq!(
        form.problems,
        [
            ("/feeds/cut", "Cut feed (mm/min): too fast"),
            ("/feeds/cut", "Cut feed (mm/min): above max_cut"),
            ("/corner/0", "Corner (mm): not above min"),
            ("/hold#", "Hold: unsupported_axis_mode: rotary")
        ]
        .map(|(k, p)| (k.to_owned(), p.to_owned()))
    );
    // The Advanced section holding the marked choice opens.
    assert!(form.has_error(&f[1], ""));
}

/// Click-to-locate (M2b.3) with sections: a section adds no pointer level, so the engine's
/// pointer finds a field in one; a field in a collapsed "Advanced" section opens it, and is
/// focused and marked with the message.
#[test]
fn locating_a_field_in_a_collapsed_advanced_section_opens_it() {
    let f = fields();
    let mut h = harness(Form::load(
        &f,
        &json!({ "feeds": { "cut": 1000, "lead": 300 } }),
    ));
    // Drawn collapsed first, as the user sees it before the message is located.
    assert!(h.query_by_label("Lead feed (mm/min)").is_none());
    let form = &h.state().form;
    assert_eq!(
        form.field_key("/feeds/lead").as_deref(),
        Some("/feeds/lead")
    );
    // In a titled section, and a pointer below a field goes to that field.
    assert_eq!(
        form.field_key("/feeds/cut/x").as_deref(),
        Some("/feeds/cut")
    );
    assert!(!h.state_mut().form.locate("/nowhere", "no such field"));
    assert!(
        h.state_mut()
            .form
            .locate("/feeds/lead", "must be at most the cut feed")
    );
    h.run();
    assert!(h.get_by_label("Lead feed (mm/min)").is_focused());
    h.get_by_label("⚠ must be at most the cut feed");
    let form = &h.state().form;
    assert_eq!(form.focused.as_deref(), Some("/feeds/lead"));
    assert_eq!(form.focus, None);
    // Locating marks the field; it does not change the value.
    assert_eq!(form.values["/feeds/lead"], "300");
}

/// The cylinder in the setup form (M2h.6): diameter, length and an axis from X, Y and Z, written
/// as the format's axis vector, centre (over the part's box's), radius and length.
/// A list of strings (M2n.1) is typed as words or ticked from its options; it is written as an
/// array, an empty one too, in the order loaded and then ticked, and a word that is no option
/// is a problem at the field.
#[test]
fn a_list_of_strings_is_typed_or_ticked() {
    let f = vec![
        Field::new(
            "Chain",
            "/chain",
            Kind::Strings {
                options: Vec::new(),
            },
        ),
        Field::new(
            "Turns",
            "/turns",
            Kind::Strings {
                options: vec!["cw".to_owned(), "ccw".to_owned()],
            },
        ),
    ];
    let v = json!({ "chain": ["X", "Y", "Z"], "turns": ["ccw", "cw"], "keep": 1 });
    let mut form = Form::load(&f, &v);
    assert_eq!(form.values["/chain"], "X, Y, Z");
    assert_eq!(form.values["/turns"], "ccw, cw");
    // Unchanged, it is written as it was: the order of a file is kept.
    assert_eq!(form.build(&f), Some(v));
    // Commas, spaces or both separate the words; none is an empty array, never an absent one.
    form.values.insert("/chain".into(), " A,B  C ,".into());
    form.values.insert("/turns".into(), String::new());
    assert_eq!(
        form.build(&f),
        Some(json!({ "chain": ["A", "B", "C"], "turns": [], "keep": 1 }))
    );
    assert!(form.changed());
    form.values.insert("/turns".into(), "cw, sideways".into());
    assert_eq!(form.build(&f), None);
    assert_eq!(form.errors["/turns"], "`sideways` is not one of cw, ccw");
    // A value that is no array of strings loads as none, never a panic.
    for odd in [
        json!(null),
        json!(7),
        json!({ "chain": 7, "turns": [1, "cw", null] }),
    ] {
        let form = Form::load(&f, &odd);
        assert_eq!(form.values["/chain"], "", "{odd}");
    }
    assert_eq!(
        Form::load(&f, &json!({ "turns": [1, "cw", null] })).values["/turns"],
        "cw"
    );
    // Ticked on screen: a box per option, named after the field and the option.
    let form = Form::load(&f, &json!({ "chain": [], "turns": ["ccw"] }));
    let mut h = harness_with(form, f.clone());
    h.get_by_label("Turns: cw").click();
    h.run();
    assert_eq!(h.state().form.values["/turns"], "ccw, cw");
    h.get_by_label("Turns: ccw").click();
    h.run();
    assert_eq!(h.state().form.values["/turns"], "cw");
    assert!(h.state().form.left || h.state().form.changed());
}

/// A value that is a bare word or an object (M2n.1: a rotary axis's range) is a switch: on,
/// the word; off, the object's fields.
#[test]
fn a_word_or_an_object_is_a_switch_over_its_fields() {
    let f = vec![Field::new(
        "Turns without limit",
        "/range",
        Kind::WordOr {
            word: "continuous".to_owned(),
            fields: vec![
                Field::req("Range from (deg)", "/min"),
                Field::req("Range to (deg)", "/max"),
            ],
        },
    )];
    let word = json!({ "range": "continuous", "keep": 1 });
    let limited = json!({ "range": { "min": -90.0, "max": 90.0 }, "keep": 1 });
    let mut form = Form::load(&f, &word);
    assert_eq!(form.values["/range#"], "true");
    assert_eq!(form.build(&f), Some(word.clone()));
    // Switched off, the fields are required.
    form.values.insert("/range#".into(), "false".into());
    assert_eq!(form.build(&f), None);
    assert_eq!(form.errors["/range/min"], "required");
    form.values.insert("/range/min".into(), "-90".into());
    form.values.insert("/range/max".into(), "90".into());
    assert_eq!(form.build(&f), Some(limited.clone()));
    // Loaded as an object, and switched back on.
    let mut form = Form::load(&f, &limited);
    assert_eq!(form.values["/range#"], "false");
    assert_eq!(form.values["/range/max"], "90");
    assert_eq!(form.build(&f), Some(limited.clone()));
    assert_eq!(form.field_key("/range").as_deref(), Some("/range#"));
    form.values.insert("/range#".into(), "true".into());
    assert_eq!(form.build(&f), Some(word));
    // An absent value shows the switch on.
    assert_eq!(Form::load(&f, &json!({})).values["/range#"], "true");
    // On screen: the fields show only while the switch is off; the reset arrow puts the
    // whole value back.
    let mut h = harness_with(Form::load(&f, &limited), f.clone());
    assert!(h.query_by_label("Range from (deg)").is_some());
    h.get_by_label("Turns without limit").click();
    h.run();
    assert!(h.query_by_label("Range from (deg)").is_none());
    assert_eq!(h.state().form.values["/range#"], "true");
    h.get_by_label("Reset Turns without limit").click();
    h.run();
    assert_eq!(h.state().form.values["/range#"], "false");
    assert!(h.query_by_label("Range from (deg)").is_some());
}

mod cylinder {
    use super::*;
    use crate::view3d::scene::Bounds;

    const PART: Bounds = Bounds {
        min: [10.0, 10.0, 0.0],
        max: [70.0, 50.0, 15.0],
    };

    fn fields(around: Around) -> Vec<Field> {
        vec![Field::new(
            "Cylinder size (mm)",
            "/c",
            Kind::SizedCylinder { around },
        )]
    }

    #[test]
    fn a_new_cylinder_is_centred_on_the_part_along_the_axis_chosen() {
        let f = fields(Around::Part(PART));
        let mut form = Form::load(&f, &json!({}));
        // A new cylinder's axis is X.
        assert_eq!(form.values["/c/axis"], "x");
        form.values.insert("/c/size/0".into(), "30".into());
        form.values.insert("/c/size/1".into(), "90".into());
        assert_eq!(
            form.build(&f),
            Some(json!({ "c": {
                "axis": [1.0, 0.0, 0.0], "center": [40.0, 30.0, 7.5],
                "radius": 15.0, "length": 90.0
            } }))
        );
        form.values.insert("/c/axis".into(), "y".into());
        assert_eq!(form.build(&f).unwrap()["c"]["axis"], json!([0.0, 1.0, 0.0]));
        // A diameter not above 0 is the diameter's error.
        form.values.insert("/c/size/0".into(), "0".into());
        assert_eq!(form.build(&f), None);
        assert!(
            form.errors["/c/size/0"].contains("above 0"),
            "{:?}",
            form.errors
        );
    }

    #[test]
    fn a_loaded_cylinder_keeps_its_numbers_and_its_axis_sense() {
        let f = fields(Around::Part(PART));
        let v = json!({ "c": {
            "axis": [0, 0, -1], "center": [1.5, 2.5, 3.5], "radius": 12.5, "length": 40
        } });
        let mut form = Form::load(&f, &v);
        assert_eq!(form.values["/c/axis"], "z");
        assert_eq!(form.values["/c/size/0"], "25");
        assert_eq!(form.values["/c/size/1"], "40");
        // Untouched: exactly as loaded.
        assert_eq!(form.build(&f), Some(v.clone()));
        // A new length: the axis keeps its sense, the centre goes over the part's.
        form.values.insert("/c/size/1".into(), "50".into());
        assert_eq!(
            form.build(&f),
            Some(json!({ "c": {
                "axis": [0, 0, -1], "center": [40.0, 30.0, 7.5],
                "radius": 12.5, "length": 50.0
            } }))
        );
        // The validator's problems land on the fields that show them.
        assert_eq!(form.field_key("/c/radius").as_deref(), Some("/c/size/0"));
        assert_eq!(form.field_key("/c/length").as_deref(), Some("/c/size/1"));
        assert_eq!(form.field_key("/c/axis/1").as_deref(), Some("/c/axis"));
    }

    #[test]
    fn a_cylinder_along_another_axis_is_kept_as_it_is() {
        let f = fields(Around::Part(PART));
        let v = json!({ "c": {
            "axis": [1, 1, 0], "center": [0, 0, 0], "radius": 5, "length": 20
        } });
        let mut form = Form::load(&f, &v);
        assert_eq!(form.values["/c/axis"], "other");
        form.values.insert("/c/size/1".into(), "99".into());
        assert_eq!(form.build(&f), Some(v));
    }

    #[test]
    fn a_new_cylinder_needs_the_parts_box() {
        let f = fields(Around::Unknown("the 3D view is being updated".into()));
        let mut form = Form::load(&f, &json!({}));
        form.values.insert("/c/size/0".into(), "30".into());
        form.values.insert("/c/size/1".into(), "90".into());
        assert_eq!(form.build(&f), None);
        assert!(
            form.errors["/c/axis"].contains("not known"),
            "{:?}",
            form.errors
        );
    }
}

/// M2l.16: fields that follow an optional group from elsewhere (`while_on`, under Advanced)
/// are built while the group is on and write nothing while it is off, a value typed in them
/// included; a group switched off is absent.
#[test]
fn fields_that_follow_a_group_write_only_while_it_is_on() {
    let f = vec![
        Field::new(
            "Passes",
            "/a",
            Kind::Group {
                optional: true,
                fields: vec![Field::num("Engagement (deg)", "/deg")],
            },
        ),
        Field::advanced(vec![
            Field::section("Passes", vec![Field::num("Radius (mm)", "/a/r")]).while_on("/a"),
        ]),
    ];
    let on = json!({ "a": { "deg": 90.0, "r": 1.0 } });
    let mut form = Form::load(&f, &on);
    assert_eq!(form.values["/a/r"], "1");
    assert_eq!(form.build(&f), Some(on));
    form.values.insert("/a/r".into(), "2".into());
    assert_eq!(
        form.build(&f),
        Some(json!({ "a": { "deg": 90.0, "r": 2.0 } }))
    );
    // Off: the group is absent, the radius typed in it with it.
    form.values.insert("/a#".into(), "false".into());
    assert_eq!(form.build(&f), Some(json!({})));
    // Never on: a radius typed writes nothing.
    let mut form = Form::load(&f, &json!({}));
    form.values.insert("/a/r".into(), "3".into());
    assert_eq!(form.build(&f), Some(json!({})));
}
