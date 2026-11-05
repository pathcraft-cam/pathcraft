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

/// The pairs of `pairs` under WCAG AA for text (4.5 : 1), with their ratios.
fn text_contrast_failures(pairs: &[(String, Color32, Color32)]) -> Vec<String> {
    pairs
        .iter()
        .filter(|(_, fg, bg)| contrast(*fg, *bg) < 4.5)
        .map(|(what, fg, bg)| format!("{what}: {:.2}", contrast(*fg, *bg)))
        .collect()
}

/// WCAG 2.2 AA (M2b.24, review K2): every text colour the theme defines reads at 4.5 : 1 or
/// more on every background it is drawn on, in every state; the table covers the hierarchy on
/// every surface, the severities, the badges, the notices' tints, the buttons' states and the
/// selected and hovered rows and tabs.
#[test]
fn every_text_reads_at_wcag_aa() {
    let pairs = text_pairs();
    assert!(pairs.len() > 100, "{}", pairs.len());
    assert_eq!(text_contrast_failures(&pairs), Vec::<String>::new());
    // Each colour of the palette that text is drawn in is in the table, on every surface.
    for fg in [
        color::HEADING,
        color::TEXT,
        color::LABEL,
        color::HINT,
        color::ERROR,
        color::WARNING,
        color::INFO,
        color::OK,
    ] {
        for bg in [
            color::APP,
            color::PANEL,
            color::RIBBON,
            color::GROUP,
            color::SELECTION,
        ] {
            assert!(
                pairs.iter().any(|(_, f, b)| *f == fg && *b == bg),
                "{fg:?} on {bg:?}"
            );
        }
    }
    // A changed field's tint (M2d.5), at rest and hovered: its value, a combo's hovered text
    // and an empty field's default read on it.
    for bg in [color::CHANGED, color::CHANGED_HOVER] {
        for fg in [color::HEADING, color::TEXT, color::HINT] {
            assert!(
                pairs.iter().any(|(_, f, b)| *f == fg && *b == bg),
                "{fg:?} on {bg:?}"
            );
        }
    }
    // The hierarchy stays ordered: heading, text, label, hint from the lightest.
    let l = [color::HEADING, color::TEXT, color::LABEL, color::HINT].map(luminance);
    assert!(l.windows(2).all(|w| w[0] > w[1]), "{l:?}");
}

/// The palette before M2b.24 fails the same test where the review measured it (K2): the text
/// on a hovered primary button, the hints on a group and on the ribbon, any text on the old
/// selection's teal; ordinary text on the old accent is the review's 3.5 : 1.
#[test]
fn the_old_palette_fails_at_wcag_aa() {
    let old_accent = Color32::from_rgb(22, 128, 116);
    let old_accent_hover = Color32::from_rgb(28, 148, 134);
    let old_hint = Color32::from_rgb(128, 138, 152);
    let old_error = Color32::from_rgb(240, 98, 88);
    let old_selection = Color32::from_rgb(28, 82, 78);
    let old = [
        ("white on hovered accent", Color32::WHITE, old_accent_hover),
        ("text on accent", color::TEXT, old_accent),
        ("hint on group", old_hint, color::GROUP),
        ("hint on ribbon", old_hint, color::RIBBON),
        ("error on group", old_error, color::GROUP),
        ("hint on selection", old_hint, old_selection),
        ("error on selection", old_error, old_selection),
    ]
    .map(|(w, f, b)| (w.to_owned(), f, b));
    assert_eq!(text_contrast_failures(&old).len(), old.len());
    assert!((contrast(color::TEXT, old_accent) - 3.45).abs() < 0.05);
}

/// The focus ring stands out of every surface and fill it is drawn around (WCAG 2.2, 3 : 1),
/// and differs from the selection.
#[test]
fn the_focus_ring_stands_out() {
    for (what, bg) in focus_neighbours() {
        assert!(contrast(color::FOCUS, bg) >= 3.0, "{what}");
    }
    assert!(contrast(color::FOCUS, color::SELECTION_STROKE) >= 3.0);
}

/// Body text is drawn heavier than egui's default for the light bundled face (review K2): a
/// glyph's edge pixels (half covered or less, most of a thin stroke at 11 to 13 points) are
/// more opaque, and so is its mean pixel.
#[test]
fn text_is_drawn_heavier_than_egui_draws_it() {
    let ctx = egui::Context::default();
    apply(&ctx);
    let style = ctx.style_of(egui::Theme::Dark);
    let f = style.visuals.text_options.color_transfer_function;
    assert_eq!(f, TEXT_COVERAGE);
    let default = egui::epaint::FontColorTransferFunction::DARK_MODE_DEFAULT;
    for i in 1..=5 {
        let c = i as f32 / 10.0;
        assert!(
            f.alpha_from_coverage(c) > default.alpha_from_coverage(c),
            "{c}"
        );
    }
    let mean = |f: egui::epaint::FontColorTransferFunction| {
        (0..100)
            .map(|i| f.alpha_from_coverage((i as f32 + 0.5) / 100.0))
            .sum::<f32>()
            / 100.0
    };
    assert!(
        mean(f) > mean(default) + 0.04,
        "{} {}",
        mean(f),
        mean(default)
    );
    assert_eq!(f.alpha_from_coverage(1.0), 1.0);
    assert_eq!(f.alpha_from_coverage(0.0), 0.0);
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
        "Tool name",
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
    // Readable: every text colour on every background it is drawn on (M2b.24).
    assert_eq!(text_contrast_failures(&text_pairs()), Vec::<String>::new());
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
    let mut h = Harness::builder().with_size([360.0, 520.0]).build_ui_state(
        |ui: &mut Ui, d: &mut Demo| {
            demo_ui(ui, d);
            focus_ring(ui.ctx());
        },
        d,
    );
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

/// The rectangles of the focus rings drawn last frame.
fn focus_rings(h: &Harness<'_, Demo>) -> Vec<egui::Rect> {
    fn walk(s: &Shape, out: &mut Vec<egui::Rect>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            Shape::Rect(r) if r.stroke.color == color::FOCUS && r.stroke.width >= 2.0 => {
                out.push(r.rect);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// The label of the widget with the keyboard focus.
fn focused_label(h: &Harness<'_, Demo>) -> Option<String> {
    h.query_all(crate::harness::egui_kittest::kittest::by().predicate(|n| n.is_focused()))
        .next()
        .and_then(|n| n.accesskit_node().label())
}

/// A visible keyboard focus (M2b.24, review K4): Tab moves the focus through the field, the
/// buttons (not the disabled one), the Advanced header and the tab, and each one has the ring
/// drawn around it; a click with the pointer hides the ring until a key is pressed again.
#[test]
fn the_keyboard_focus_is_visible_on_every_kind_of_widget() {
    let mut h = demo(false);
    assert!(focus_rings(&h).is_empty());
    let mut seen = Vec::new();
    for _ in 0..7 {
        h.key_press(egui::Key::Tab);
        h.run();
        let label = focused_label(&h).expect("a widget has the focus");
        let widget = h.get_by_label(&label).rect();
        let rings = focus_rings(&h);
        assert_eq!(rings.len(), 1, "{label}: {rings:?}");
        assert!(
            rings[0].contains_rect(widget),
            "{label}: {rings:?} {widget:?}"
        );
        seen.push(label);
    }
    assert_eq!(
        seen,
        [
            "Cut feed (mm/min)",
            "Apply",
            "Fit",
            "Calculate",
            "Advanced",
            "Messages",
            "Cut feed (mm/min)"
        ]
    );
    // Space on the focused button presses it.
    h.key_press(egui::Key::Tab);
    h.run();
    assert_eq!(focused_label(&h).as_deref(), Some("Apply"));
    h.key_press(egui::Key::Space);
    h.run();
    assert_eq!(h.state().clicked, ["Apply"]);
    // A pointer click: no ring, until the keyboard is used again.
    h.get_by_label("Fit").click();
    h.run();
    assert!(focus_rings(&h).is_empty());
    h.key_press(egui::Key::Tab);
    h.run();
    assert_eq!(focus_rings(&h).len(), 1);
}
