//! PathCraft's look (architecture §9.1: dark theme only), in one place: the palette, spacing,
//! the text hierarchy, and the widgets every panel builds with.
//!
//! The design is PathCraft's own (AGENTS.md rule 8): a dark slate background, panels a step
//! lighter, titled groups as framed cards, buttons filled and raised with a teal accent for
//! the one primary action of a group, input fields sunk below the surface with their label in
//! a column on the left and their unit on the right. Icons are drawn in code ([`crate::icons`]).
//!
//! What builds on it:
//!
//! * text: [`heading`] (a panel's title), [`title`] (a group's), [`label`], [`hint`] (small,
//!   dimmed explanations), [`status`] (an icon and coloured text for a [`Severity`]);
//! * structure: [`group`] (a framed, titled group of what belongs together), [`advanced`] (a
//!   collapsed "Advanced" section inside an editor), [`ribbon_group`] (a ribbon group with its
//!   name under its buttons), [`tab`] and [`tabs`] (tab strips, with an optional [`Badge`]);
//! * actions: [`ActionButton`] (filled and raised; [`Tone::Primary`] for the accent,
//!   [`Tone::Quiet`] for a flat destructive one;
//!   [`IconSize::Small`] puts the icon before the text, [`IconSize::Large`] above it, for the
//!   ribbon), with the shortcuts [`button`], [`primary`] and [`icon_button`];
//! * fields: [`field_row`] lays out any field widget with its label, unit, hint, tooltip and
//!   error ([`FieldRow`]); [`text_field`] is the common case; [`split_unit`] takes a unit off
//!   a label such as "Cut feed (mm/min)";
//! * messages: [`notice`] (a framed message with its severity's colour and icon) and [`badge`]
//!   (a count, for a tab).
//!
//! Widgets keep egui's accessibility labels: a button's label is its text, a field's is its full
//! label with the unit ("Cut feed (mm/min)"), so the UI tests and the control channel find them
//! by the same names as before. A button whose short text needs its context to be told apart
//! is named apart from it ([`ActionButton::named`]): an editor's *Apply* is "Apply operation"
//! (M2d.6).

use crate::icons::Icon;
use egui::Color32;
use egui::CornerRadius;
use egui::FontId;
use egui::Frame;
use egui::InnerResponse;
use egui::Margin;
use egui::Response;
use egui::RichText;
use egui::Role;
use egui::Sense;
use egui::Shape;
use egui::Stroke;
use egui::TextStyle;
use egui::Ui;
use egui::Vec2;
use egui::Widget;
use egui::WidgetInfo;
use egui::WidgetText;
use egui::vec2;

/// The palette. Backgrounds go from the darkest (fields) to the lightest (buttons).
pub mod color {
    use egui::Color32;

    /// Behind everything: the 3D view's surroundings, the status bar.
    pub const APP: Color32 = Color32::from_rgb(24, 27, 32);
    /// The side and bottom panels.
    pub const PANEL: Color32 = Color32::from_rgb(31, 35, 41);
    /// The ribbon, a step above the panels.
    pub const RIBBON: Color32 = Color32::from_rgb(37, 42, 49);
    /// A titled group inside a panel.
    pub const GROUP: Color32 = Color32::from_rgb(38, 43, 51);
    pub const GROUP_STROKE: Color32 = Color32::from_rgb(52, 59, 69);
    /// Input fields: sunk below the surface.
    pub const FIELD: Color32 = Color32::from_rgb(18, 20, 24);
    pub const FIELD_HOVER: Color32 = Color32::from_rgb(22, 25, 30);
    pub const FIELD_STROKE: Color32 = Color32::from_rgb(64, 71, 82);
    /// A field whose value differs from the saved one (M2d.5): a dark amber, the colour of
    /// the footer's "Unsaved changes" dimmed, on which text and hints read at 4.5 : 1.
    pub const CHANGED: Color32 = Color32::from_rgb(54, 44, 20);
    pub const CHANGED_HOVER: Color32 = Color32::from_rgb(62, 51, 24);
    pub const CHANGED_STROKE: Color32 = Color32::from_rgb(132, 100, 42);
    /// Buttons: raised above the surface.
    pub const BUTTON: Color32 = Color32::from_rgb(64, 72, 84);
    pub const BUTTON_HOVER: Color32 = Color32::from_rgb(78, 88, 102);
    pub const BUTTON_PRESSED: Color32 = Color32::from_rgb(50, 56, 66);
    pub const BUTTON_STROKE: Color32 = Color32::from_rgb(92, 102, 117);
    /// The light edge along a raised button's top.
    pub const BUTTON_HIGHLIGHT: Color32 = Color32::from_rgb(108, 118, 133);
    /// The accent: the primary action of a group, the selection. Dark enough that white text
    /// on it reads at 4.5 : 1 in every state (M2b.24).
    pub const ACCENT: Color32 = Color32::from_rgb(18, 116, 105);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(22, 126, 115);
    pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(14, 96, 87);
    pub const ACCENT_STROKE: Color32 = Color32::from_rgb(52, 178, 160);
    pub const ACCENT_HIGHLIGHT: Color32 = Color32::from_rgb(72, 190, 172);
    /// A selected row or tab: a dark teal, so that every text colour, the severities' too,
    /// reads on it at 4.5 : 1 (M2b.24).
    pub const SELECTION: Color32 = Color32::from_rgb(22, 52, 52);
    /// The edge of a selected row of the job tree.
    pub const SELECTION_STROKE: Color32 = Color32::from_rgb(40, 104, 98);
    /// The keyboard focus ring (M2b.24): light, at least 3 : 1 against every surface and fill
    /// it is drawn around (WCAG 2.2, 1.4.11 and 2.4.7).
    pub const FOCUS: Color32 = Color32::from_rgb(140, 232, 218);
    /// Text: headings, ordinary text, field labels, hints and units.
    pub const HEADING: Color32 = Color32::from_rgb(240, 243, 247);
    pub const TEXT: Color32 = Color32::from_rgb(214, 219, 227);
    pub const LABEL: Color32 = Color32::from_rgb(172, 181, 194);
    pub const HINT: Color32 = Color32::from_rgb(150, 160, 174);
    /// Severities.
    pub const ERROR: Color32 = Color32::from_rgb(246, 116, 106);
    pub const WARNING: Color32 = Color32::from_rgb(236, 172, 64);
    pub const INFO: Color32 = Color32::from_rgb(110, 168, 232);
    pub const OK: Color32 = Color32::from_rgb(96, 192, 128);
    /// The drop shadow under raised buttons and windows.
    pub const SHADOW: Color32 = Color32::from_black_alpha(120);
}

/// Spacing, in points.
pub mod space {
    /// Between the parts of one thing (an icon and its text).
    pub const XS: f32 = 3.0;
    /// Between widgets in a row.
    pub const S: f32 = 6.0;
    /// Between rows, and a group's inner margin.
    pub const M: f32 = 8.0;
    /// Between groups.
    pub const L: f32 = 12.0;
    /// Around a panel's content.
    pub const XL: f32 = 16.0;
}

/// Corner radii.
pub const RADIUS: u8 = 4;
pub const GROUP_RADIUS: u8 = 6;

/// Text sizes, in points: the hierarchy from a panel's heading down to a hint.
pub mod size {
    /// The least height of a small [`super::ActionButton`].
    pub const SMALL_BUTTON: f32 = 18.0;
    pub const HEADING: f32 = 16.0;
    pub const TITLE: f32 = 13.5;
    pub const BODY: f32 = 13.0;
    pub const SMALL: f32 = 11.0;
    pub const MONO: f32 = 12.5;
    /// Icons beside text, and above it in large buttons.
    pub const ICON: f32 = 14.0;
    pub const ICON_LARGE: f32 = 24.0;
    /// The height of a ribbon group's buttons: a large button, or three small ones stacked.
    pub const RIBBON: f32 = 58.0;
    /// The least width of a large ribbon button, so that their icons line up in a row.
    pub const RIBBON_BUTTON: f32 = 58.0;
    /// The least room a text wraps in; in less it is cut instead ([`super::icon_text`]).
    pub const WRAP_MIN: f32 = 120.0;
    /// The ribbon's row of tabs.
    pub const TAB_ROW: f32 = 30.0;
    /// The ribbon's height, its frame included: the row of tabs and one row of groups with
    /// their names. Fixed: nothing in the ribbon makes it taller (M2b.8).
    pub const RIBBON_PANEL: f32 = 122.0;
    /// Below this window width the ribbon's buttons show their icons alone, their names in
    /// their tooltips (M2b.8).
    pub const RIBBON_COMPACT: f32 = 1100.0;
    /// The status bar's height, its frame included: one line, never more (M2b.8).
    pub const STATUS_BAR: f32 = 32.0;

    /// The least size of the 3D view's panel in a window of `window` points: two fifths of
    /// the window each way, at least 320 × 240. The side and bottom panels never take more
    /// than leaves this (M2b.8).
    pub fn view_min(window: egui::Vec2) -> egui::Vec2 {
        egui::vec2((0.4 * window.x).max(320.0), (0.4 * window.y).max(240.0))
    }

    /// The least size of the 3D view's canvas in a window of `window` points: the view's
    /// least size less its margins and 80 points for the rows above the canvas (the view's
    /// buttons, playback, legend); more rows than that scroll (M2b.8).
    pub fn canvas_min(window: egui::Vec2) -> egui::Vec2 {
        view_min(window) - egui::vec2(16.0, 80.0)
    }
}

/// Whether the window is narrower than [`size::RIBBON_COMPACT`]: the ribbon shows its
/// buttons as icons alone and the status bar its values without their names.
pub fn narrow(ctx: &egui::Context) -> bool {
    ctx.content_rect().width() < size::RIBBON_COMPACT
}

fn compact_id() -> egui::Id {
    egui::Id::unique("pathcraft_ribbon_compact")
}

/// Whether the ribbon shows its buttons as icons alone this frame: in a [`narrow`] window, or
/// where the selected tab's groups with their texts do not fit (the ribbon decides,
/// [`set_ribbon_compact`]).
pub fn ribbon_compact(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(compact_id()))
        .unwrap_or_else(|| narrow(ctx))
}

/// Sets what [`ribbon_compact`] says for the rest of the frame.
pub fn set_ribbon_compact(ctx: &egui::Context, compact: bool) {
    ctx.data_mut(|d| d.insert_temp(compact_id(), compact));
}

/// How glyph coverage becomes opacity: a gamma below egui's dark-mode default (about 0.5),
/// for a heavier stroke of the light bundled face (M2b.24).
pub const TEXT_COVERAGE: egui::epaint::FontColorTransferFunction =
    egui::epaint::FontColorTransferFunction::Gamma(0.28);

/// Every text colour on every background the UI draws it on, by name, for the contrast test
/// (WCAG 2.2 AA, 4.5 : 1 for text, M2b.24): the text hierarchy on the surfaces, the severities
/// as text, on a badge and in a notice's tint, a button's text in each state, the selected
/// and hovered rows and tabs. Disabled widgets are left out (WCAG exempts inactive controls).
pub fn text_pairs() -> Vec<(String, Color32, Color32)> {
    use color::*;
    let mut v = Vec::new();
    let mut add = |what: &str, fg: Color32, bg: Color32| v.push((what.to_owned(), fg, bg));
    let surfaces = [
        ("app", APP),
        ("panel", PANEL),
        ("ribbon", RIBBON),
        ("group", GROUP),
        ("field", FIELD),
        // A hovered row of the job tree, and a tooltip (egui's window fill).
        ("hovered row", GROUP),
        ("selected row or tab", SELECTION),
    ];
    let texts = [
        ("heading", HEADING),
        ("text", TEXT),
        ("label", LABEL),
        ("hint", HINT),
    ];
    for (s, bg) in surfaces {
        for (t, fg) in texts {
            add(&format!("{t} on {s}"), fg, bg);
        }
        if bg != FIELD {
            for sev in Severity::ALL {
                add(&format!("{sev:?} on {s}"), sev.color(), bg);
            }
        }
    }
    for sev in Severity::ALL {
        add(&format!("count on a {sev:?} badge"), FIELD, sev.color());
        for (s, under) in [("panel", PANEL), ("group", GROUP)] {
            let tint = over(notice_fill(sev), under);
            add(&format!("{sev:?} in its notice on {s}"), sev.color(), tint);
            for (t, fg) in texts {
                add(&format!("{t} in a {sev:?} notice on {s}"), fg, tint);
            }
        }
    }
    for (s, bg) in [
        ("button", BUTTON),
        ("hovered button", BUTTON_HOVER),
        ("pressed button", BUTTON_PRESSED),
    ] {
        add(&format!("text on a {s}"), TEXT, bg);
    }
    for (s, bg) in [
        ("primary button", ACCENT),
        ("hovered primary button", ACCENT_HOVER),
        ("pressed primary button", ACCENT_PRESSED),
    ] {
        add(&format!("text on a {s}"), Color32::WHITE, bg);
    }
    // A quiet button (M2d.6, an editor's *Delete*): flat on the panel, a group's fill while
    // hovered or pressed.
    for (s, bg) in [("quiet button", PANEL), ("hovered quiet button", GROUP)] {
        add(&format!("text on a {s}"), ERROR, bg);
    }
    add("label on a hovered tab", LABEL, BUTTON_PRESSED);
    // A changed field (M2d.5): its value, a combo's hovered text and an empty field's default.
    for (s, bg) in [
        ("changed field", CHANGED),
        ("hovered changed field", CHANGED_HOVER),
    ] {
        for (t, fg) in [("heading", HEADING), ("text", TEXT), ("hint", HINT)] {
            add(&format!("{t} on a {s}"), fg, bg);
        }
    }
    add("a picked item's note on a panel", ACCENT_HIGHLIGHT, PANEL);
    add("an inspector's title on a panel", HEADING, PANEL);
    v
}

/// `c` painted over the opaque `bg`, blended as egui blends: premultiplied, in gamma space.
pub fn over(c: Color32, bg: Color32) -> Color32 {
    let a = u16::from(c.a());
    let mix = |f: u8, b: u8| {
        let v = u16::from(f) + (u16::from(b) * (255 - a) + 127) / 255;
        u8::try_from(v).unwrap_or(u8::MAX)
    };
    Color32::from_rgb(mix(c.r(), bg.r()), mix(c.g(), bg.g()), mix(c.b(), bg.b()))
}

/// The surfaces and fills a focus ring is drawn around or beside, for its contrast test
/// (WCAG 2.2, 3 : 1 for a focus indicator).
pub fn focus_neighbours() -> Vec<(&'static str, Color32)> {
    use color::*;
    vec![
        ("app", APP),
        ("panel", PANEL),
        ("ribbon", RIBBON),
        ("group", GROUP),
        ("field", FIELD),
        ("button", BUTTON),
        ("hovered button", BUTTON_HOVER),
        ("primary button", ACCENT),
        ("hovered primary button", ACCENT_HOVER),
        ("selected row", SELECTION),
    ]
}

/// The look of the whole UI: called once on the context (`crate::apply_style`).
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(egui::Theme::Dark, style);
}

/// Sets the palette, spacing and text sizes on a style.
pub fn style(s: &mut egui::Style) {
    use egui::FontFamily::Monospace;
    use egui::FontFamily::Proportional;
    s.text_styles = [
        (TextStyle::Heading, FontId::new(size::HEADING, Proportional)),
        (TextStyle::Body, FontId::new(size::BODY, Proportional)),
        (TextStyle::Button, FontId::new(size::BODY, Proportional)),
        (TextStyle::Small, FontId::new(size::SMALL, Proportional)),
        (TextStyle::Monospace, FontId::new(size::MONO, Monospace)),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = vec2(space::S, 5.0);
    sp.button_padding = vec2(10.0, 3.0);
    sp.interact_size = vec2(40.0, 22.0);
    sp.indent = space::L;
    sp.window_margin = Margin::same(space::L as i8);
    sp.menu_margin = Margin::same(space::S as i8);
    sp.combo_width = 120.0;
    sp.icon_width = 16.0;
    sp.icon_width_inner = 9.0;
    sp.icon_spacing = space::S;

    let v = &mut s.visuals;
    v.dark_mode = true;
    v.override_text_color = None;
    v.panel_fill = color::PANEL;
    v.window_fill = color::PANEL;
    v.window_stroke = Stroke::new(1.0, color::GROUP_STROKE);
    v.window_corner_radius = CornerRadius::same(GROUP_RADIUS);
    v.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.extreme_bg_color = color::FIELD;
    v.text_edit_bg_color = Some(color::FIELD);
    v.faint_bg_color = color::GROUP;
    v.code_bg_color = color::FIELD;
    v.hyperlink_color = color::INFO;
    v.warn_fg_color = color::WARNING;
    v.error_fg_color = color::ERROR;
    v.weak_text_color = Some(color::HINT);
    // Ubuntu Light, egui's one bundled proportional face, drawn heavier: the glyphs' edge
    // coverage is raised more than egui's dark-mode curve does, so 11 to 13 point text reads
    // close to a Regular weight (review K2, M2b.24). A Regular face from `PATHCRAFT_FONTS_DIR`
    // goes in front of it when the app is given one (D45).
    v.text_options.color_transfer_function = TEXT_COVERAGE;
    v.selection.bg_fill = color::SELECTION;
    v.selection.stroke = Stroke::new(1.0, color::HEADING);
    v.text_cursor.stroke = Stroke::new(2.0, color::ACCENT_STROKE);
    v.indent_has_left_vline = true;
    v.collapsing_header_frame = false;
    v.button_frame = true;

    let r = CornerRadius::same(RADIUS);
    let w = &mut v.widgets;
    // Labels, separators, the lines of indented groups.
    w.noninteractive.bg_fill = color::PANEL;
    w.noninteractive.weak_bg_fill = color::PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, color::GROUP_STROKE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.noninteractive.corner_radius = r;
    // At rest: buttons filled (weak_bg_fill), fields and check boxes sunk (bg_fill).
    w.inactive.weak_bg_fill = color::BUTTON;
    w.inactive.bg_fill = color::FIELD;
    w.inactive.bg_stroke = Stroke::new(1.0, color::FIELD_STROKE);
    w.inactive.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.inactive.corner_radius = r;
    w.inactive.expansion = 0.0;
    w.hovered.weak_bg_fill = color::BUTTON_HOVER;
    w.hovered.bg_fill = color::FIELD_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, color::BUTTON_HIGHLIGHT);
    w.hovered.fg_stroke = Stroke::new(1.5, color::HEADING);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.weak_bg_fill = color::BUTTON_PRESSED;
    w.active.bg_fill = color::FIELD;
    w.active.bg_stroke = Stroke::new(1.0, color::ACCENT_STROKE);
    w.active.fg_stroke = Stroke::new(1.5, color::HEADING);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open.weak_bg_fill = color::BUTTON_PRESSED;
    w.open.bg_fill = color::FIELD;
    w.open.bg_stroke = Stroke::new(1.0, color::ACCENT_STROKE);
    w.open.fg_stroke = Stroke::new(1.0, color::HEADING);
    w.open.corner_radius = r;
}

/// The frame of a panel of the layout.
pub fn panel_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(space::M as i8, space::S as i8))
}

// ---------------------------------------------------------------------------------------------
// Text.

/// A panel's title ("Inspector", "3D view").
pub fn heading(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(
        RichText::new(text)
            .size(size::HEADING)
            .color(color::HEADING),
    )
}

/// A group's or a section's title.
pub fn title(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).size(size::TITLE).color(color::HEADING))
}

/// Ordinary text.
pub fn label(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).color(color::TEXT))
}

/// A short explanation: small and dimmed; wraps.
pub fn hint(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(color::HINT)).wrap())
}

/// How serious a message, finding or status is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Ok,
}

impl Severity {
    pub const ALL: [Severity; 4] = [
        Severity::Error,
        Severity::Warning,
        Severity::Info,
        Severity::Ok,
    ];

    pub fn color(self) -> Color32 {
        match self {
            Severity::Error => color::ERROR,
            Severity::Warning => color::WARNING,
            Severity::Info => color::INFO,
            Severity::Ok => color::OK,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Severity::Error => Icon::Error,
            Severity::Warning => Icon::Warning,
            Severity::Info => Icon::Info,
            Severity::Ok => Icon::Verified,
        }
    }
}

/// An icon in the text's colour, `size` points square, as part of a row.
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        icon.paint(ui.painter(), rect, color);
    }
    response
}

/// Coloured text with its severity's icon before it. The label is `text` alone.
pub fn status(ui: &mut Ui, severity: Severity, text: impl Into<String>) -> Response {
    icon_text(ui, severity.icon(), severity.color(), text)
}

/// Text with an icon before it on one line at most `width` wide: cut with an ellipsis when it
/// is longer, the whole text in its tooltip (and its accessibility label). The response
/// covers both.
pub fn status_fit(
    ui: &mut Ui,
    icon_: Icon,
    color: Color32,
    text: impl Into<RichText>,
    width: f32,
) -> Response {
    // As high as its text, not a row of buttons (three lines fit a ribbon group).
    ui.allocate_ui_with_layout(
        vec2(width, size::ICON),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::XS + 1.0;
            icon(ui, icon_, size::ICON, color);
            ui.add(egui::Label::new(text.into().color(color)).truncate());
        },
    )
    .response
}

/// Text with an icon before it, both in `color`. The label is `text` alone.
///
/// The text wraps in the room left on its row; where that is less than [`size::WRAP_MIN`] it is
/// cut instead, the whole text in its tooltip, because a narrow column would wrap it a letter
/// per line (review C28, M2b.8).
pub fn icon_text(ui: &mut Ui, icon_: Icon, color: Color32, text: impl Into<String>) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS + 1.0;
        icon(ui, icon_, size::ICON, color);
        let label = egui::Label::new(RichText::new(text).color(color));
        if ui.available_width() < size::WRAP_MIN {
            ui.add(label.truncate())
        } else {
            ui.add(label.wrap())
        }
    })
    .inner
}

// ---------------------------------------------------------------------------------------------
// Structure.

/// The frame of a titled group.
pub fn group_frame() -> Frame {
    Frame::new()
        .fill(color::GROUP)
        .stroke(Stroke::new(1.0, color::GROUP_STROKE))
        .corner_radius(CornerRadius::same(GROUP_RADIUS))
        .inner_margin(Margin::same(space::M as i8))
}

/// A framed group of what belongs together, its title on top, the full width of the parent.
pub fn group<R>(ui: &mut Ui, title_: &str, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    group_with(ui, None, title_, add)
}

/// [`group`] with an icon before the title.
pub fn group_with<R>(
    ui: &mut Ui,
    icon_: Option<Icon>,
    title_: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    group_about(ui, icon_, title_, None, add)
}

/// [`group_with`] whose title says in its tooltip (and accessibility description) what the
/// group is for: `about`, the note that would otherwise crowd the group (M2d.3).
pub fn group_about<R>(
    ui: &mut Ui,
    icon_: Option<Icon>,
    title_: &str,
    about: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let r = group_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !title_.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS + 2.0;
                if let Some(i) = icon_ {
                    icon(ui, i, size::ICON, color::LABEL);
                }
                let t = title(ui, title_);
                if let Some(a) = about {
                    t.on_hover_text(a);
                }
            });
            ui.add_space(space::XS);
        }
        add(ui)
    });
    ui.add_space(space::XS);
    r
}

/// A collapsed section titled "Advanced" for the fields most jobs leave at their defaults.
/// `open` forces it open (a field inside has an error); otherwise the user opens and closes
/// it and egui remembers it under `id_salt`. Returns the contents' result when open.
pub fn advanced<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    advanced_labelled(ui, "Advanced", id_salt, open, None, add)
}

/// [`advanced`] whose header has `label` as its accessibility label ("Advanced operation
/// fields"); it still reads "Advanced". While it is folded and `changed` holds a note
/// ("Changed fields inside: Step down, Entry", M2d.5), its header has the changed dot before
/// its text and the note as its tooltip and accessibility description, so that a change is
/// never hidden; unfolded, the fields show their own marks. The header's text keeps the room
/// for the dot either way, so it does not move.
pub fn advanced_labelled<R>(
    ui: &mut Ui,
    label: &str,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    changed: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut text = egui::text::LayoutJob::default();
    text.append(
        "Advanced",
        CHANGED_GUTTER,
        egui::TextFormat {
            font_id: FontId::proportional(size::BODY),
            color: color::LABEL,
            ..Default::default()
        },
    );
    let header = egui::CollapsingHeader::new(text)
        .id_salt(("advanced", id_salt))
        .default_open(false);
    let header = if open {
        header.open(Some(true))
    } else {
        header
    };
    let r = header.show(ui, add);
    let label = label.to_owned();
    r.header_response
        .widget_info(move || WidgetInfo::labeled(Role::DisclosureTriangle, true, label.clone()));
    let folded = r.body_returned.is_none();
    if folded && changed.is_some() {
        // The header's text starts one indent in (egui's collapsing header), after the room.
        let rect = r.header_response.rect;
        changed_dot(ui, rect.left() + ui.spacing().indent, rect.center().y);
        mark_changed(ui, r.header_response, changed);
    }
    r.body_returned
}

/// A group of the ribbon: its content in a row [`size::RIBBON`] high (large buttons, stacks of
/// small ones from [`ribbon_stack`], fields), its name centred underneath, a thin line after it.
/// Every group of a tab has the same height, so their names line up. The name is a label of
/// its own (tests find a group by it). The groups of a tab stand in one row that never wraps
/// (M2b.8): below [`size::RIBBON_COMPACT`] their buttons show icons alone, so that they fit.
pub fn ribbon_group<R>(
    ui: &mut Ui,
    name: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        // In the ribbon's horizontal scroll area the width is unbounded.
        let width = ui.available_width().min(4096.0);
        let inner = ui
            .allocate_ui_with_layout(
                vec2(width, size::RIBBON),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_height(size::RIBBON);
                    ui.spacing_mut().item_spacing.x = space::S;
                    add(ui)
                },
            )
            .inner;
        let width = ui.min_rect().width();
        ui.allocate_ui_with_layout(
            vec2(width, 14.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(RichText::new(name).size(size::SMALL).color(color::HINT))
                        .extend(),
                );
            },
        );
        inner
    });
    // The line between groups, the full height of the group and its name, in the middle of the
    // space after it.
    let rect = r.response.rect;
    let x = rect.right() + ui.spacing().item_spacing.x / 2.0;
    ui.painter().add(Shape::line_segment(
        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
        Stroke::new(1.0, color::GROUP_STROKE),
    ));
    r
}

/// A column of a ribbon group: small buttons (or fields) stacked, up to three in its height.
/// Its text is not wrapped, so the group keeps its width. It holds no
/// notes (M2d.3): what a button is for is in its tooltip.
pub fn ribbon_stack<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        add(ui)
    })
}

/// A number on a tab or beside a title: how many messages of a severity there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub count: usize,
    pub severity: Severity,
}

/// A small pill with a count; its label is the number.
pub fn badge(ui: &mut Ui, b: Badge) -> Response {
    let text = b.count.to_string();
    let font = FontId::proportional(size::SMALL);
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font, color::FIELD);
    let size = vec2((galley.size().x + 10.0).max(18.0), 16.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(8), b.severity.color());
        p.galley(rect.center() - galley.size() / 2.0, galley, color::FIELD);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.clone()));
    response
}

/// One tab of a tab strip: text, an accent line under the selected one, an optional badge.
/// Its label is `text` alone, the badge is drawn beside it.
pub fn tab(ui: &mut Ui, selected: bool, text: &str, badge_: Option<Badge>) -> Response {
    let font = FontId::proportional(size::BODY);
    let fg = if selected {
        color::HEADING
    } else {
        color::LABEL
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let badge_w = badge_.map_or(0.0, |b| {
        let digits = b.count.to_string().len() as f32;
        (digits * 7.0 + 10.0).max(18.0) + space::XS + 1.0
    });
    let size = vec2(galley.size().x + 20.0 + badge_w, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if selected {
            Some(color::SELECTION)
        } else if response.hovered() {
            Some(color::BUTTON_PRESSED)
        } else {
            None
        };
        if let Some(bg) = bg {
            p.rect_filled(
                rect,
                CornerRadius {
                    nw: RADIUS,
                    ne: RADIUS,
                    sw: 0,
                    se: 0,
                },
                bg,
            );
        }
        if selected {
            let y = rect.bottom() - 1.0;
            p.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                Stroke::new(2.0, color::ACCENT_STROKE),
            );
        }
        let text_pos = egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0);
        p.galley(text_pos, galley, fg);
        if let Some(b) = badge_ {
            let bt = b.count.to_string();
            let g = p.layout_no_wrap(bt, FontId::proportional(size::SMALL), color::FIELD);
            let w = (g.size().x + 10.0).max(18.0);
            let br = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 10.0 - w, rect.center().y - 8.0),
                vec2(w, 16.0),
            );
            p.rect_filled(br, CornerRadius::same(8), b.severity.color());
            p.galley(br.center() - g.size() / 2.0, g, color::FIELD);
        }
    }
    let label = text.to_owned();
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, label.clone())
    });
    response
}

/// A tab strip over `all`: clicking a tab makes it `current`.
pub fn tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    all: &[T],
    text: impl Fn(T) -> &'static str,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for t in all {
            if tab(ui, *current == *t, text(*t), None).clicked() {
                *current = *t;
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Keyboard focus.

fn focus_visible_id() -> egui::Id {
    egui::Id::unique("pathcraft_focus_visible")
}

/// Whether the focus ring shows: the keyboard was used after the last pointer press, as a
/// browser shows `:focus-visible`. A click into a field shows its cursor, not a ring.
pub fn focus_visible(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(focus_visible_id()))
        .unwrap_or(false)
}

/// The keyboard focus ring (M2b.24, review K4): a light ring [`color::FOCUS`], 2 points wide,
/// around the widget that has keyboard focus, whatever kind it is (a button, a field, a tab,
/// a row of the job tree, a check box), drawn on that widget's layer once per frame after
/// everything else. Shown while the keyboard was used last ([`focus_visible`]). Returns the
/// ring's rectangle when it is drawn.
pub fn focus_ring(ctx: &egui::Context) -> Option<egui::Rect> {
    let mut visible = focus_visible(ctx);
    ctx.input(|i| {
        for e in &i.events {
            match e {
                egui::Event::Key { pressed: true, .. } => visible = true,
                egui::Event::PointerButton { pressed: true, .. } => visible = false,
                _ => {}
            }
        }
    });
    ctx.data_mut(|d| d.insert_temp(focus_visible_id(), visible));
    if !visible {
        return None;
    }
    let id = ctx.memory(|m| m.focused())?;
    let r = ctx.read_response(id)?;
    // Scrolled out of its area: nothing to draw.
    if !r.interact_rect.is_positive() {
        return None;
    }
    let ring = r.rect.expand(2.0);
    // Past its area's clip by the ring's width, never further.
    let painter = ctx
        .layer_painter(r.layer_id)
        .with_clip_rect(r.interact_rect.expand(4.0));
    painter.rect_stroke(
        ring,
        CornerRadius::same(RADIUS + 1),
        Stroke::new(2.0, color::FOCUS),
        egui::StrokeKind::Inside,
    );
    Some(ring)
}

/// Moves the keyboard focus to the first widget drawn after this point in `ui` that takes
/// focus (the inspector's first field or button, for Enter on a row of the job tree): egui's
/// Tab from an anchor here, in this frame.
pub fn focus_next_here(ui: &mut Ui) {
    let id = ui.scope_id().with("pathcraft_focus_anchor");
    let rect = egui::Rect::from_min_size(ui.cursor().min, Vec2::ZERO);
    ui.memory_mut(|m| {
        m.request_focus(id);
        m.move_focus(egui::FocusDirection::Next);
    });
    ui.interact(rect, id, Sense::FOCUSABLE);
}

// ---------------------------------------------------------------------------------------------
// Buttons.

/// How much a button stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    /// Filled and raised: every action.
    #[default]
    Normal,
    /// The accent: the one main action of a group (Calculate, Apply, Export).
    Primary,
    /// Quiet and destructive: flat, its text and icon in the error colour, filled only while
    /// hovered or pressed; an editor's *Delete* (M2d.6), set apart from its *Apply*.
    Quiet,
}

/// Where a button's icon goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSize {
    /// Before the text, at the text's size.
    #[default]
    Small,
    /// Above the text, larger: the main actions of a ribbon group.
    Large,
}

/// A filled, raised button with an optional icon. Its accessibility label is its text (or,
/// for an icon-only button, the text given to [`ActionButton::icon_only`]).
#[must_use = "add it to a Ui"]
pub struct ActionButton<'a> {
    text: &'a str,
    icon: Option<Icon>,
    size: IconSize,
    tone: Tone,
    show_text: bool,
    small: bool,
    min_height: f32,
    /// The accessibility name when it differs from the text shown.
    name: Option<&'a str>,
}

impl<'a> ActionButton<'a> {
    pub fn new(text: &'a str) -> Self {
        ActionButton {
            text,
            name: None,
            icon: None,
            size: IconSize::Small,
            tone: Tone::Normal,
            show_text: true,
            small: false,
            min_height: 0.0,
        }
    }

    /// An icon without visible text; `text` is its label and should be its tooltip.
    pub fn icon_only(icon: Icon, text: &'a str) -> Self {
        ActionButton {
            show_text: false,
            ..ActionButton::new(text).icon(icon)
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Named `name` for the accessibility tree (and the tests) while it shows its short text:
    /// the selection mode's *Done* is "Done choosing geometry" (M2d.1).
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    pub fn large(mut self) -> Self {
        self.size = IconSize::Large;
        self
    }

    pub fn size(mut self, size: IconSize) -> Self {
        self.size = size;
        self
    }

    pub fn primary(mut self) -> Self {
        self.tone = Tone::Primary;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Less padding, for buttons in lists (Locate, Copy) and the ribbon's small buttons.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// At least `h` high (a large ribbon button fills its group's height); the content stays
    /// centred.
    pub fn min_height(mut self, h: f32) -> Self {
        self.min_height = h;
        self
    }
}

impl Widget for ActionButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let font = FontId::proportional(if self.small {
            size::SMALL + 1.0
        } else {
            size::BODY
        });
        let text_color = match self.tone {
            Tone::Primary => Color32::WHITE,
            Tone::Normal => color::TEXT,
            Tone::Quiet => color::ERROR,
        };
        let galley = self.show_text.then(|| {
            ui.painter()
                .layout_no_wrap(self.text.to_owned(), font, text_color)
        });
        let text_size = galley.as_ref().map_or(Vec2::ZERO, |g| g.size());
        let (pad, gap) = if self.small {
            (vec2(6.0, 1.0), space::XS)
        } else {
            (vec2(10.0, 3.0), space::XS + 2.0)
        };
        let icon_side = match (self.icon, self.size) {
            (None, _) => 0.0,
            (Some(_), IconSize::Small) => size::ICON,
            (Some(_), IconSize::Large) => size::ICON_LARGE,
        };
        let content = match self.size {
            IconSize::Large if self.icon.is_some() && galley.is_some() => vec2(
                text_size.x.max(icon_side),
                icon_side + space::XS + text_size.y,
            ),
            _ => {
                let gap = if self.icon.is_some() && galley.is_some() {
                    gap
                } else {
                    0.0
                };
                vec2(icon_side + gap + text_size.x, icon_side.max(text_size.y))
            }
        };
        let min_h = if self.small {
            size::SMALL_BUTTON
        } else {
            ui.spacing().interact_size.y
        };
        let mut size = content + pad * 2.0;
        size.y = size.y.max(min_h);
        if !self.show_text {
            // Square at its own height; a taller one (a large ribbon button) stays narrow.
            size.x = size.x.max(size.y);
        }
        size.y = size.y.max(self.min_height);
        if self.size == IconSize::Large && self.icon.is_some() && self.show_text {
            size.x = size.x.max(size::RIBBON_BUTTON);
        }
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let pressed = response.is_pointer_button_down_on();
            let hovered = response.hovered();
            let (fill, stroke, highlight) = match (self.tone, pressed, hovered) {
                (Tone::Primary, true, _) => (color::ACCENT_PRESSED, color::ACCENT_STROKE, None),
                (Tone::Primary, false, true) => (
                    color::ACCENT_HOVER,
                    color::ACCENT_HIGHLIGHT,
                    Some(color::ACCENT_HIGHLIGHT),
                ),
                (Tone::Primary, false, false) => (
                    color::ACCENT,
                    color::ACCENT_STROKE,
                    Some(color::ACCENT_HIGHLIGHT),
                ),
                (Tone::Normal, true, _) => (color::BUTTON_PRESSED, color::BUTTON_STROKE, None),
                (Tone::Normal, false, true) => (
                    color::BUTTON_HOVER,
                    color::BUTTON_HIGHLIGHT,
                    Some(color::BUTTON_HIGHLIGHT),
                ),
                (Tone::Normal, false, false) => (
                    color::BUTTON,
                    color::BUTTON_STROKE,
                    Some(color::BUTTON_HIGHLIGHT),
                ),
                // Flat: the surface's colour at rest, a group's while hovered or pressed.
                (Tone::Quiet, true, _) | (Tone::Quiet, false, true) => {
                    (color::GROUP, color::GROUP_STROKE, None)
                }
                (Tone::Quiet, false, false) => (Color32::TRANSPARENT, color::GROUP_STROKE, None),
            };
            let raised = self.tone != Tone::Quiet;
            let r = CornerRadius::same(RADIUS);
            // Raised: a shadow under it while it is not pressed, a light top edge.
            let body = if pressed {
                rect.translate(vec2(0.0, 1.0))
            } else {
                rect
            };
            if !pressed && raised {
                painter.rect_filled(rect.translate(vec2(0.0, 1.5)), r, color::SHADOW);
            }
            painter.rect(
                body,
                r,
                fill,
                Stroke::new(1.0, stroke),
                egui::StrokeKind::Inside,
            );
            if let Some(h) = highlight {
                let y = body.top() + 1.5;
                let x0 = body.left() + f32::from(RADIUS);
                let x1 = body.right() - f32::from(RADIUS);
                if x1 > x0 {
                    painter.line_segment(
                        [egui::pos2(x0, y), egui::pos2(x1, y)],
                        Stroke::new(1.0, h.gamma_multiply(0.7)),
                    );
                }
            }
            let inner = body.shrink2(pad);
            let fg = text_color;
            match (self.icon, self.size, galley) {
                (Some(i), IconSize::Large, Some(g)) => {
                    // The icon above the text, the two centred in a button taller than both.
                    let top = inner.center().y - content.y / 2.0;
                    let ir = egui::Rect::from_center_size(
                        egui::pos2(inner.center().x, top + icon_side / 2.0),
                        Vec2::splat(icon_side),
                    );
                    i.paint(painter, ir, fg);
                    let pos = egui::pos2(
                        inner.center().x - g.size().x / 2.0,
                        top + content.y - g.size().y,
                    );
                    painter.galley(pos, g, fg);
                }
                (icon_, _, g) => {
                    let mut x = inner.center().x - content.x / 2.0;
                    if let Some(i) = icon_ {
                        let ir = egui::Rect::from_min_size(
                            egui::pos2(x, inner.center().y - icon_side / 2.0),
                            Vec2::splat(icon_side),
                        );
                        i.paint(painter, ir, fg);
                        x += icon_side + gap;
                    }
                    if let Some(g) = g {
                        let pos = egui::pos2(x, inner.center().y - g.size().y / 2.0);
                        painter.galley(pos, g, fg);
                    }
                }
            }
        }
        let text = self.name.unwrap_or(self.text).to_owned();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text.clone()));
        response
    }
}

/// A button: filled and raised.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(ActionButton::new(text))
}

/// The primary action of a group, in the accent colour.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(ActionButton::new(text).primary())
}

/// A button with an icon before its text.
pub fn icon_button(ui: &mut Ui, icon_: Icon, text: &str) -> Response {
    ui.add(ActionButton::new(text).icon(icon_))
}

// ---------------------------------------------------------------------------------------------
// Fields.

/// The units a label may end in, in parentheses: `"Cut feed (mm/min)"`.
pub const UNITS: [&str; 13] = [
    "mm", "mm/min", "in", "in/min", "rpm", "deg", "s", "%", "× Ø", "× full", "mm/s²", "deg/min",
    "deg/s²",
];

/// Splits a trailing unit off a label: `"Cut feed (mm/min)"` gives `("Cut feed",
/// Some("mm/min"))`; a label without one of [`UNITS`] is returned whole.
pub fn split_unit(label: &str) -> (&str, Option<&str>) {
    let Some(body) = label.strip_suffix(')') else {
        return (label, None);
    };
    let Some((name, unit)) = body.rsplit_once(" (") else {
        return (label, None);
    };
    if UNITS.contains(&unit) && !name.trim().is_empty() {
        (name, Some(unit))
    } else {
        (label, None)
    }
}

/// What a field row shows around the field itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct FieldRow<'a> {
    /// The name in the label column (without the unit).
    pub label: &'a str,
    /// Shown after the field, dimmed.
    pub unit: Option<&'a str>,
    /// One line under the field, dimmed: a state the user must see while working (where a
    /// value came from, the value in a second unit), never an explanation (M2d.3: those are
    /// [`FieldRow::about`]).
    pub hint: Option<&'a str>,
    /// What the field is for, in a few words: first in the label's tooltip, never drawn under
    /// the field (M2d.3); the form also makes it the field's accessibility description.
    pub about: Option<&'a str>,
    /// On hovering the label, after [`FieldRow::about`].
    pub tooltip: Option<&'a str>,
    /// Under the field in the error colour; it replaces the hint.
    pub error: Option<&'a str>,
    /// A dot after the label: the field must be filled in.
    pub required: bool,
    /// The field's value differs from the saved one (M2d.5): a dot before the label, and this
    /// note ("Changed: was 2 mm") after the label's tooltip.
    pub changed: Option<&'a str>,
    /// With `changed`, the whole field is tinted ([`tint_changed`]); a caller that tints the
    /// changed parts of a field itself (a point's) leaves it off.
    pub tint: bool,
    /// With a `changed` note that names the saved value ("Changed: was 2 mm", M2g.5), the
    /// field has a reset arrow at the end of its label column, just before the field
    /// ([`reset_arrow`]); [`FieldRow::changed`] sets it. A caller that cannot reset the field
    /// leaves it off.
    pub reset: bool,
}

impl<'a> FieldRow<'a> {
    /// A row for `label`, the unit split off it ([`split_unit`]).
    pub fn new(label: &'a str) -> Self {
        let (label, unit) = split_unit(label);
        FieldRow {
            label,
            unit,
            ..FieldRow::default()
        }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    /// What the field is for ([`FieldRow::about`]): in the label's tooltip.
    pub fn about(mut self, about: &'a str) -> Self {
        self.about = Some(about);
        self
    }

    pub fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// The label's tooltip: what the field is for, the longer tooltip, then the changed note,
    /// each a paragraph; `None` when there is none of them.
    pub fn label_tooltip(&self) -> Option<String> {
        let parts: Vec<&str> = [self.about, self.tooltip, self.changed]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }

    pub fn error(mut self, error: Option<&'a str>) -> Self {
        self.error = error;
        self
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Marked as changed with `note` ([`FieldRow::changed`]), the field tinted; `None` leaves
    /// it unmarked.
    pub fn changed(mut self, note: Option<&'a str>) -> Self {
        self.changed = note;
        self.tint = note.is_some();
        self.reset = note.is_some();
        self
    }
}

/// How the note of a changed field that has a saved value starts (M2d.5): "Changed: was 2 mm".
/// Only such a field has a reset arrow (M2g.5); a field that was not there (an added list
/// item's) has nothing to go back to.
pub const CHANGED_WAS: &str = "Changed: was ";

/// The room at the end of a field's label column for its reset arrow (M2g.5), kept on every
/// label so that labels do not move when a value changes.
pub const RESET_SLOT: f32 = 16.0;

/// The accessibility name of the reset arrow of the field labelled `label`: "Reset Step down".
pub fn reset_name(label: &str) -> String {
    format!("Reset {label}")
}

/// Where the label of the reset arrow clicked this frame is kept until its form takes it.
fn reset_id() -> egui::Id {
    egui::Id::unique("pathcraft_field_reset")
}

/// The reset arrow of a changed field (M2g.5, like a slicer's settings panel: a circular arrow
/// beside the changed value), in `rect`: the field labelled `label` goes back to `was`, the
/// value last applied, which its tooltip names. It runs no command: a click is kept for the
/// form ([`take_reset`]), which puts the saved value back into its fields.
pub fn reset_arrow(ui: &mut Ui, rect: egui::Rect, label: &str, was: &str) -> Response {
    let name = reset_name(label);
    let id = ui.scope_id().with(("field-reset", label));
    let r = ui.interact(rect, id, Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if r.hovered() {
            color::TEXT
        } else {
            color::HINT
        };
        Icon::Undo.paint(ui.painter(), rect.shrink(1.0), color);
    }
    let info = name.clone();
    r.widget_info(move || WidgetInfo::labeled(Role::Button, true, info.clone()));
    let r = r.on_hover_text(format!(
        "{name}: back to {was}, the value last applied (runs no command)"
    ));
    if r.clicked() {
        let label = label.to_owned();
        ui.data_mut(|d| d.insert_temp(reset_id(), label));
    }
    r
}

/// Whether the reset arrow of the field labelled `label` was clicked this frame; the click is
/// taken, so that it resets one field once.
pub fn take_reset(ui: &Ui, label: &str) -> bool {
    ui.data_mut(|d| {
        let hit = d.get_temp::<String>(reset_id()).is_some_and(|l| l == label);
        if hit {
            d.remove::<String>(reset_id());
        }
        hit
    })
}

/// Drops a reset click no field took (a form drawn to its end).
pub fn clear_reset(ui: &Ui) {
    ui.data_mut(|d| d.remove::<String>(reset_id()));
}

/// The room before a field's label for the dot of a changed field (M2d.5), kept on every
/// label so that labels line up and do not move when a value changes.
pub const CHANGED_GUTTER: f32 = 9.0;

/// The dot before the label of a changed field (M2d.5), drawn in code (not a glyph) so that
/// a change is not shown by colour alone; `y` is the middle of the label's first line.
pub fn changed_dot(ui: &Ui, left: f32, y: f32) {
    ui.painter()
        .circle_filled(egui::pos2(left + 3.5, y), 3.0, color::WARNING);
}

/// Paints the fields drawn in `ui` from here on as changed (M2d.5): text fields, choices and
/// check boxes take the [`color::CHANGED`] fill and edge.
pub fn tint_changed(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.extreme_bg_color = color::CHANGED;
    v.text_edit_bg_color = Some(color::CHANGED);
    let w = &mut v.widgets;
    for (state, fill) in [
        (&mut w.inactive, color::CHANGED),
        (&mut w.hovered, color::CHANGED_HOVER),
        (&mut w.active, color::CHANGED),
        (&mut w.open, color::CHANGED),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
    }
    w.inactive.bg_stroke = Stroke::new(1.0, color::CHANGED_STROKE);
}

/// Field `r` marked as changed with `note` (M2d.5): the note is its accessibility description
/// (its label stays its name, its value its value) and its tooltip. Without a note `r` is
/// returned as it is.
pub fn mark_changed(ui: &Ui, r: Response, note: Option<&str>) -> Response {
    let Some(note) = note else {
        return r;
    };
    let text = note.to_owned();
    ui.ctx()
        .accesskit_node_builder(r.id, |node| node.set_description(text));
    r.on_hover_text(note)
}

/// Field `r` with what it is for (`about`, M2d.3: in its label's tooltip, no line under it)
/// and, when it is changed, its changed note ([`mark_changed`]) as its accessibility
/// description: the note first, so that "Changed: …" starts it.
pub fn describe_field(
    ui: &Ui,
    r: Response,
    changed: Option<&str>,
    about: Option<&str>,
) -> Response {
    let r = mark_changed(ui, r, changed);
    if let Some(a) = about {
        let text = match changed {
            Some(c) => format!("{c}\n\n{a}"),
            None => a.to_owned(),
        };
        ui.ctx()
            .accesskit_node_builder(r.id, |node| node.set_description(text));
    }
    r
}

/// The label of a field that is not a [`field_row`] (a list, a matrix): `name` in the label
/// colour after the [`CHANGED_GUTTER`], with the changed dot while `changed` holds a note and
/// after the name the reset arrow while the note names the saved value ([`reset_arrow`],
/// M2g.5); its tooltip `tooltip` and then the note.
pub fn block_label(ui: &mut Ui, name: &str, tooltip: &str, changed: Option<&str>) -> Response {
    let row = ui.horizontal(|ui| {
        ui.add_space(CHANGED_GUTTER);
        ui.label(RichText::new(name).color(color::LABEL))
    });
    let r = row.inner;
    if changed.is_some() {
        changed_dot(ui, row.response.rect.left(), r.rect.center().y);
    }
    if let Some(was) = changed.and_then(|n| n.strip_prefix(CHANGED_WAS)) {
        let side = RESET_SLOT - 2.0;
        let centre = egui::pos2(r.rect.right() + 4.0 + side / 2.0, r.rect.center().y);
        reset_arrow(
            ui,
            egui::Rect::from_center_size(centre, Vec2::splat(side)),
            name,
            was,
        );
    }
    let r = r.on_hover_text(tooltip);
    mark_changed(ui, r, changed)
}

/// The width of the label column in a panel `available` points wide.
pub fn label_width(available: f32) -> f32 {
    (available * 0.44).clamp(84.0, 180.0)
}

/// Below this width a field row puts its label on a line of its own above the field, so that
/// neither the label nor the field is cut short in a narrow panel (M2b.20).
pub const STACK_BELOW: f32 = 260.0;

/// Whether a field row `available` points wide puts its label above the field.
pub fn stacked(available: f32) -> bool {
    available < STACK_BELOW
}

/// The font of a field's unit.
fn unit_font() -> FontId {
    FontId::proportional(size::SMALL + 1.0)
}

/// The width a unit takes after a field: the widest of [`UNITS`] and a gap, so that units line
/// up and none is cut short (the review found "mm/…", M2b.20).
fn unit_width(ui: &Ui) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    let widest = UNITS
        .iter()
        .map(|u| {
            ui.painter()
                .layout_no_wrap((*u).to_owned(), unit_font(), color::HINT)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    widest.ceil() + gap + 2.0
}

/// The width [`field_row`] gives a field in `ui` (with a unit after it or not), for a field
/// that chooses what to show before it is drawn (a default too long for it, M2b.20).
pub fn field_width(ui: &Ui, unit: bool) -> f32 {
    let available = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let unit_w = if unit { unit_width(ui) } else { 0.0 };
    let label = if stacked(available) {
        0.0
    } else {
        label_width(available) + gap
    };
    (available - label - gap - unit_w).max(40.0)
}

/// Whether `text` fits on one line in `width` points, in the body font.
pub fn fits(ui: &Ui, text: &str, width: f32) -> bool {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(size::BODY),
        color::TEXT,
    );
    galley.size().x <= width
}

/// Where the texts drawn cut short are kept for the tests ([`take_cuts`]).
fn cuts_id() -> egui::Id {
    egui::Id::unique("pathcraft_cut_texts")
}

/// Notes that `text` was drawn cut short. Kept once each, at most 64, until [`take_cuts`].
pub fn note_cut(ctx: &egui::Context, text: &str) {
    ctx.data_mut(|d| {
        let cuts = d.get_temp_mut_or_default::<Vec<String>>(cuts_id());
        if cuts.len() < 64 && !cuts.iter().any(|c| c == text) {
            cuts.push(text.to_owned());
        }
    });
}

/// The texts drawn cut short since the last call (M2b.20: an editor cuts none).
pub fn take_cuts(ctx: &egui::Context) -> Vec<String> {
    ctx.data_mut(|d| d.remove_temp::<Vec<String>>(cuts_id()))
        .unwrap_or_default()
}

/// Lays out one field: its label in the left column (painted; the field carries the label for
/// accessibility), then `add` with the width the field may take, the unit, and the error or the
/// state line ([`FieldRow::hint`]) underneath; what the field is for is in the label's tooltip. Combo boxes inside `add` look like fields (sunk), not like buttons.
///
/// Nothing is cut short (M2b.20): a label too long for its column wraps in it, and in a panel
/// narrower than [`STACK_BELOW`] the label stands on a line of its own above the field, which
/// then takes the panel's width; the unit column fits the widest unit.
pub fn field_row<R>(ui: &mut Ui, row: FieldRow<'_>, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let available = ui.available_width();
    let stack = stacked(available);
    let lw = if stack {
        available
    } else {
        label_width(available)
    };
    let unit_w = if row.unit.is_some() {
        unit_width(ui)
    } else {
        0.0
    };
    // The label, wrapped in its column; its response carries the tooltip.
    let label = |ui: &mut Ui| {
        let h = ui.spacing().interact_size.y;
        let job = egui::text::LayoutJob::simple(
            row.label.to_owned(),
            FontId::proportional(size::BODY),
            color::LABEL,
            lw - 8.0 - CHANGED_GUTTER - RESET_SLOT,
        );
        let galley = ui.painter().layout_job(job);
        let height = galley.size().y.max(if stack { 0.0 } else { h });
        let (rect, label_resp) = ui.allocate_exact_size(vec2(lw, height), Sense::hover());
        if ui.is_rect_visible(rect) {
            let pos = egui::pos2(
                rect.left() + CHANGED_GUTTER,
                rect.center().y - galley.size().y / 2.0,
            );
            let last = galley.rows.last().map(|r| r.rect());
            let end = last.map_or(pos, |r| pos + vec2(r.right(), r.center().y));
            let first = galley.rows.first().map_or(0.0, |r| r.rect().center().y);
            if row.changed.is_some() {
                changed_dot(ui, rect.left(), pos.y + first);
            }
            if let Some(was) = row
                .changed
                .filter(|_| row.reset)
                .and_then(|n| n.strip_prefix(CHANGED_WAS))
            {
                let side = RESET_SLOT - 2.0;
                let centre = egui::pos2(rect.right() - 4.0 - side / 2.0, pos.y + first);
                let arrow = egui::Rect::from_center_size(centre, Vec2::splat(side));
                reset_arrow(ui, arrow, row.label, was);
            }
            ui.painter().galley(pos, galley, color::LABEL);
            if row.required {
                ui.painter().circle_filled(
                    egui::pos2(end.x + 4.0, end.y - 3.0),
                    1.8,
                    color::ACCENT_STROKE,
                );
            }
        }
        if let Some(t) = row.label_tooltip() {
            label_resp.on_hover_text(t);
        }
    };
    // The field, then the unit in a column of its own width, so that units line up and never
    // push the row wider than its panel.
    let field = |ui: &mut Ui| {
        let gap = ui.spacing().item_spacing.x;
        let width = (ui.available_width() - gap - unit_w).max(40.0);
        let inner = ui
            .scope(|ui| {
                let w = &mut ui.visuals_mut().widgets;
                w.inactive.weak_bg_fill = color::FIELD;
                w.hovered.weak_bg_fill = color::FIELD_HOVER;
                w.active.weak_bg_fill = color::FIELD;
                w.open.weak_bg_fill = color::FIELD;
                if row.tint {
                    tint_changed(ui);
                }
                add(ui, width)
            })
            .inner;
        if let Some(u) = row.unit {
            let size = vec2(unit_w - gap, ui.spacing().interact_size.y);
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                let text = RichText::new(u).font(unit_font()).color(color::HINT);
                let galley = ui
                    .painter()
                    .layout_no_wrap(u.to_owned(), unit_font(), color::HINT);
                if galley.size().x > size.x + 0.5 {
                    note_cut(ui.ctx(), u);
                }
                ui.add(egui::Label::new(text).truncate());
            });
        }
        inner
    };
    let inner = if stack {
        label(ui);
        ui.horizontal(field).inner
    } else {
        ui.horizontal(|ui| {
            label(ui);
            field(ui)
        })
        .inner
    };
    let under = match (row.error, row.hint) {
        (Some(e), _) => Some((e, color::ERROR)),
        (None, Some(h)) => Some((h, color::HINT)),
        (None, None) => None,
    };
    if let Some((text, c)) = under {
        // Under the field where its column leaves room for a line of hint; in a narrow panel
        // from the label column, so that a one-line hint stays one line (M2b.4).
        let indent = if !stack && ui.available_width() - lw >= 240.0 {
            lw + ui.spacing().item_spacing.x
        } else {
            space::M
        };
        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(c)).wrap());
        });
    }
    inner
}

/// A single-line text field `width` points wide, sunk, with `label` as its accessibility
/// label and `placeholder` shown while it is empty.
pub fn text_edit(
    ui: &mut Ui,
    value: &mut String,
    label: &str,
    placeholder: &str,
    width: f32,
) -> Response {
    // The default shown in an empty field is cut where it is wider than the field: noted for
    // the tests (an editor shows a long one under the field instead, M2b.20).
    if value.is_empty() && !fits(ui, placeholder, width - 10.0) {
        note_cut(ui.ctx(), placeholder);
    }
    let r = ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(placeholder).color(color::HINT))
            .desired_width(width)
            .margin(Margin::symmetric(5, 3)),
    );
    inset(ui, r.rect);
    let label = label.to_owned();
    r.widget_info(move || WidgetInfo::labeled(Role::TextInput, true, label.clone()));
    r
}

/// The inner shadow along a sunk field's top edge.
pub fn inset(ui: &Ui, rect: egui::Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let y = rect.top() + 1.5;
    let x0 = rect.left() + 2.0;
    let x1 = rect.right() - 2.0;
    if x1 > x0 {
        ui.painter().line_segment(
            [egui::pos2(x0, y), egui::pos2(x1, y)],
            Stroke::new(1.0, Color32::from_black_alpha(150)),
        );
    }
}

/// A labelled text field in a [`field_row`]; `label` may end in its unit ("Safe Z (mm)"),
/// which is shown after the field. The accessibility label is `label` whole.
pub fn text_field(ui: &mut Ui, label: &str, value: &mut String, placeholder: &str) -> Response {
    field_row(ui, FieldRow::new(label), |ui, w| {
        text_edit(ui, value, label, placeholder, w)
    })
}

// ---------------------------------------------------------------------------------------------
// Messages.

/// The tint behind a message of `severity`: its colour, faint.
pub fn notice_fill(severity: Severity) -> Color32 {
    let c = severity.color();
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 22)
}

/// The frame of a message: tinted with its severity, a bar of its colour on the left.
pub fn notice_frame(severity: Severity) -> Frame {
    let c = severity.color();
    Frame::new()
        .fill(notice_fill(severity))
        .stroke(Stroke::new(1.0, c.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin {
            left: 12,
            right: space::M as i8,
            top: space::S as i8,
            bottom: space::S as i8,
        })
}

/// A message: its severity's icon and colour, then `add` (the text, what to do, actions).
pub fn notice<R>(
    ui: &mut Ui,
    severity: Severity,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let r = notice_frame(severity).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            icon(ui, severity.icon(), size::ICON + 2.0, severity.color());
            ui.vertical(|ui| add(ui)).inner
        })
        .inner
    });
    let bar = egui::Rect::from_min_max(
        r.response.rect.left_top() + vec2(1.0, 1.0),
        egui::pos2(r.response.rect.left() + 4.0, r.response.rect.bottom() - 1.0),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ne: 0,
            se: 0,
        },
        severity.color(),
    );
    r
}

/// A separator line between items of a row, in the group stroke colour.
pub fn divider(ui: &mut Ui) {
    let h = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, h), Sense::hover());
    ui.painter().add(Shape::line_segment(
        [rect.center_top(), rect.center_bottom()],
        Stroke::new(1.0, color::GROUP_STROKE),
    ));
}

/// A rich text in a colour, for widgets that take [`WidgetText`].
pub fn colored(text: impl Into<String>, c: Color32) -> WidgetText {
    RichText::new(text).color(c).into()
}

#[cfg(test)]
mod tests;
