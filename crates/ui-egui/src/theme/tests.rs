use super::*;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio.
fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn units_are_split_off_labels() {
    assert_eq!(
        split_unit("Cut feed (mm/min)"),
        ("Cut feed", Some("mm/min"))
    );
    assert_eq!(split_unit("Spindle (rpm)"), ("Spindle", Some("rpm")));
    assert_eq!(split_unit("Pass angle (deg)"), ("Pass angle", Some("deg")));
    assert_eq!(split_unit("Dwell (s)"), ("Dwell", Some("s")));
    // Not a unit, or nothing before it: the label stays whole.
    for whole in [
        "Stepover (fraction of diameter)",
        "Tool number (T)",
        "Tool id",
        "(mm)",
        " (mm)",
        "Bottom (mm",
        "",
    ] {
        assert_eq!(split_unit(whole), (whole, None), "{whole:?}");
    }
    let row = FieldRow::new("Safe Z (mm)");
    assert_eq!((row.label, row.unit), ("Safe Z", Some("mm")));
}

/// Buttons are filled and lighter than the surface; fields are darker than it (sunk); the
/// primary action has the accent; the text hierarchy is ordered and readable.
#[test]
fn buttons_fields_and_text_are_told_apart() {
    let ctx = egui::Context::default();
    apply(&ctx);
    let style = ctx.style_of(egui::Theme::Dark);
    let v = &style.visuals;
    assert!(v.dark_mode);
    let button = v.widgets.inactive.weak_bg_fill;
    let field = v.text_edit_bg_color();
    assert_eq!(button, color::BUTTON);
    assert_eq!(field, color::FIELD);
    // Surfaces from the darkest to the lightest: field < app < panel < group < button.
    let order = [
        color::FIELD,
        color::APP,
        color::PANEL,
        color::GROUP,
        color::BUTTON,
    ];
    for w in order.windows(2) {
        assert!(luminance(w[0]) < luminance(w[1]), "{:?} {:?}", w[0], w[1]);
    }
    assert!(
        contrast(button, color::PANEL) > 1.6,
        "a button stands out of the panel"
    );
    assert!(
        contrast(field, color::GROUP) > 1.25,
        "a field is sunk into its group"
    );
    assert!(
        contrast(color::ACCENT, button) > 1.2,
        "the accent differs from a button"
    );
    // Readable: text on every surface, white on the accent, hints on panels.
    for bg in [
        color::APP,
        color::PANEL,
        color::GROUP,
        color::FIELD,
        color::BUTTON,
    ] {
        assert!(contrast(color::TEXT, bg) >= 4.5, "text on {bg:?}");
    }
    assert!(contrast(Color32::WHITE, color::ACCENT) >= 4.5);
    assert!(contrast(color::HINT, color::PANEL) >= 4.0);
    assert!(contrast(color::LABEL, color::GROUP) >= 4.5);
    for s in Severity::ALL {
        assert!(contrast(s.color(), color::PANEL) >= 4.5, "{s:?}");
    }
    // The hierarchy: heading > title > body > small.
    const {
        assert!(
            size::HEADING > size::TITLE && size::TITLE > size::BODY && size::BODY > size::SMALL
        );
    }
    assert_eq!(
        style.text_styles.get(&TextStyle::Body).map(|f| f.size),
        Some(size::BODY)
    );
}

struct Demo {
    feed: String,
    clicked: Vec<&'static str>,
    advanced_open: bool,
    show_error: bool,
}

fn demo_ui(ui: &mut Ui, d: &mut Demo) {
    group_with(ui, Some(Icon::Pocket), "Feeds", |ui| {
        let err = d.show_error.then_some("⚠ not a number: fast");
        let row = FieldRow::new("Cut feed (mm/min)")
            .hint("How fast the tool moves while cutting")
            .error(err)
            .required(true);
        field_row(ui, row, |ui, w| {
            text_edit(ui, &mut d.feed, "Cut feed (mm/min)", "required", w)
        });
        if primary(ui, "Apply").clicked() {
            d.clicked.push("Apply");
        }
        if ui.add_enabled(false, ActionButton::new("Locked")).clicked() {
            d.clicked.push("Locked");
        }
        if ui.add(ActionButton::icon_only(Icon::Fit, "Fit")).clicked() {
            d.clicked.push("Fit");
        }
        if ui
            .add(ActionButton::new("Calculate").icon(Icon::Calculate).large())
            .clicked()
        {
            d.clicked.push("Calculate");
        }
        let open = d.show_error;
        d.advanced_open = advanced(ui, "demo", open, |ui| {
            hint(ui, "Rarely changed");
        })
        .is_some();
    });
    let badge_ = Some(Badge {
        count: 3,
        severity: Severity::Error,
    });
    if tab(ui, false, "Messages", badge_).clicked() {
        d.clicked.push("Messages");
    }
    badge(
        ui,
        Badge {
            count: 7,
            severity: Severity::Warning,
        },
    );
    notice(ui, Severity::Warning, |ui| label(ui, "Check the stock"));
    status(ui, Severity::Ok, "verified");
}

fn demo(show_error: bool) -> Harness<'static, Demo> {
    let d = Demo {
        feed: String::new(),
        clicked: Vec::new(),
        advanced_open: false,
        show_error,
    };
    let mut h = Harness::builder()
        .with_size([360.0, 520.0])
        .build_ui_state(demo_ui, d);
    apply(&h.ctx);
    h.run();
    h
}

/// The widgets keep their accessibility labels (the unit stays part of a field's label, the
/// badge is not part of a tab's), and they work.
#[test]
fn widgets_keep_their_labels_and_work() {
    let mut h = demo(false);
    h.get_by_label("Feeds");
    h.get_by_label("Cut feed (mm/min)").click();
    h.run();
    h.get_by_label("Cut feed (mm/min)").type_text("1200");
    h.run();
    assert_eq!(h.state().feed, "1200");
    h.get_by_label("mm/min");
    h.get_by_label("How fast the tool moves while cutting");
    assert!(h.get_by_label("Locked").accesskit_node().is_disabled());
    for b in ["Apply", "Locked", "Fit", "Calculate", "Messages"] {
        h.get_by_label(b).click();
        h.run();
    }
    assert_eq!(h.state().clicked, ["Apply", "Fit", "Calculate", "Messages"]);
    // A tab's badge is drawn beside its label, not part of it; a badge alone is its count.
    assert!(h.query_by_label("3").is_none());
    h.get_by_label("7");
    h.get_by_label("Check the stock");
    h.get_by_label("verified");
    // Advanced starts collapsed, and opens on a click.
    assert!(!h.state().advanced_open);
    assert!(h.query_by_label("Rarely changed").is_none());
    h.get_by_label("Advanced").click();
    h.run();
    assert!(h.state().advanced_open);
    h.get_by_label("Rarely changed");
}

/// An error replaces the hint under its field, and opens a collapsed section.
#[test]
fn an_error_shows_under_its_field_and_opens_advanced() {
    let h = demo(true);
    h.get_by_label("⚠ not a number: fast");
    assert!(
        h.query_by_label("How fast the tool moves while cutting")
            .is_none()
    );
    assert!(h.state().advanced_open);
    h.get_by_label("Rarely changed");
}

/// The label column, the field and the unit sit side by side on one line; a large button
/// puts its icon above its text, so it is taller than a small one.
#[test]
fn a_field_row_lines_up_label_field_and_unit() {
    let h = demo(false);
    let field = h.get_by_label("Cut feed (mm/min)").rect();
    let unit = h.get_by_label("mm/min").rect();
    assert!(field.left() >= label_width(320.0) - 1.0, "{field:?}");
    assert!(unit.left() >= field.right(), "{unit:?} {field:?}");
    assert!((unit.center().y - field.center().y).abs() < 4.0);
    let large = h.get_by_label("Calculate").rect();
    let small = h.get_by_label("Apply").rect();
    assert!(
        large.height() > small.height() + 10.0,
        "{large:?} {small:?}"
    );
}
