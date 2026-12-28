//! Collapsible panels (M2b.9, architecture §9.1, D55): the bottom panel collapses to its row
//! of tabs, the side panels (the job tree on the left, the inspector on the right) to a slim
//! strip with their icon and title, and the 3D view takes the room they free.
//!
//! * A panel collapses with the button at the end of its title row (the bottom panel: of its
//!   tabs) or its key ([`crate::actions::SHORTCUTS`]), and opens again with its strip, its
//!   key, or (the bottom panel) a click on one of its tabs. Buttons that show something in a
//!   collapsed panel open it: a tab's *Show …* buttons the bottom panel, a new item's editor
//!   and a message's field the inspector. No button opens the job tree but its own strip and
//!   key: the ribbon has no button that only selects a node of it (M2d.3).
//! * The bottom panel opens by itself on a blocking finding of the active setup's calculation
//!   (on the Verify tab) and on a new error (on the Messages tab, which then takes the toast's
//!   place); nothing else opens or collapses it (D55: no results bar).
//! * The panels' collapsed states and the sizes the user dragged them to are kept in the
//!   settings store as [`UI_NAME`] ([`PanelLayout`]); a file that cannot be read is a start-up
//!   notice, and the panels start as they do by default. A size is applied within the room the
//!   window leaves the 3D view ([`crate::PanelSizes`]), so the guard rails of M2b.8 hold in
//!   every state.
//!
//! The buttons run no command (`crate::actions::LOCAL`).

use crate::BottomTab;
use crate::Shell;
use crate::icons::Icon;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The settings name of the panel layout.
pub const UI_NAME: &str = "ui.json";

/// The schema id of the panel layout (`{"schema", "panels": {"tree", "inspector", "bottom"}}`,
/// each `{"collapsed", "width"}` or, the bottom panel, `{"collapsed", "height"}`).
pub const UI_SCHEMA: &str = "pathcraft.ui/1";

/// The largest panel layout read; a larger file is not one this shell wrote.
pub const MAX_UI_BYTES: usize = 16 * 1024;

/// The largest panel size read, in points; a size beyond any screen is not one the user
/// dragged.
pub const MAX_SIZE: f32 = 8192.0;

/// The width of a collapsed side panel's strip, and the height of the collapsed bottom panel
/// (its row of tabs and the frame's margins), in points.
pub const STRIP: f32 = 28.0;
pub const BOTTOM_COLLAPSED: f32 = 38.0;

/// The buttons that collapse and expand the panels ([`crate::actions::LOCAL`]).
pub const COLLAPSE_TREE: &str = "Collapse job tree";
pub const EXPAND_TREE: &str = "Expand job tree";
pub const COLLAPSE_INSPECTOR: &str = "Collapse inspector";
pub const EXPAND_INSPECTOR: &str = "Expand inspector";
pub const COLLAPSE_BOTTOM: &str = "Collapse bottom panel";
pub const EXPAND_BOTTOM: &str = "Expand bottom panel";

/// A panel that collapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The left panel: the job tree.
    Tree,
    /// The right panel.
    Inspector,
    /// The bottom panel: Verify, G-code, Commands, Messages.
    Bottom,
}

impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Tree, Pane::Inspector, Pane::Bottom];

    /// Its key in [`UI_NAME`].
    pub fn key(self) -> &'static str {
        match self {
            Pane::Tree => "tree",
            Pane::Inspector => "inspector",
            Pane::Bottom => "bottom",
        }
    }

    /// The name of its size in [`UI_NAME`]: a side panel's width, the bottom panel's height.
    pub fn size_key(self) -> &'static str {
        match self {
            Pane::Tree | Pane::Inspector => "width",
            Pane::Bottom => "height",
        }
    }

    /// Its title, as its heading and its strip show it.
    pub fn title(self) -> &'static str {
        match self {
            Pane::Tree => "Job tree",
            Pane::Inspector => "Inspector",
            Pane::Bottom => "Bottom panel",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Pane::Tree => Icon::Tree,
            Pane::Inspector => Icon::Inspector,
            Pane::Bottom => Icon::Report,
        }
    }

    /// The label of the button that collapses it.
    pub fn collapse_label(self) -> &'static str {
        match self {
            Pane::Tree => COLLAPSE_TREE,
            Pane::Inspector => COLLAPSE_INSPECTOR,
            Pane::Bottom => COLLAPSE_BOTTOM,
        }
    }

    /// The label of the button (a side panel: its strip) that expands it.
    pub fn expand_label(self) -> &'static str {
        match self {
            Pane::Tree => EXPAND_TREE,
            Pane::Inspector => EXPAND_INSPECTOR,
            Pane::Bottom => EXPAND_BOTTOM,
        }
    }

    /// The chevrons of its buttons: towards the window's edge to collapse, away to expand.
    fn chevrons(self) -> (Icon, Icon) {
        match self {
            Pane::Tree => (Icon::ChevronLeft, Icon::ChevronRight),
            Pane::Inspector => (Icon::ChevronRight, Icon::ChevronLeft),
            Pane::Bottom => (Icon::ChevronDown, Icon::ChevronUp),
        }
    }

    /// The least size of the panel while it is open ([`crate::PanelSizes`]).
    fn min_size(self) -> f32 {
        match self {
            Pane::Tree | Pane::Inspector => crate::SIDE_MIN,
            Pane::Bottom => crate::BOTTOM_MIN,
        }
    }

    /// The pane whose collapse or expand button is labelled `label`, and whether it collapses.
    pub fn of_label(label: &str) -> Option<(Pane, bool)> {
        Pane::ALL.into_iter().find_map(|p| {
            if label == p.collapse_label() {
                Some((p, true))
            } else if label == p.expand_label() {
                Some((p, false))
            } else {
                None
            }
        })
    }
}

/// One panel's state: whether it is collapsed, and the size the user dragged it to (`None`:
/// the window's default, [`crate::PanelSizes`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PaneState {
    pub collapsed: bool,
    pub size: Option<f32>,
}

/// The panels' states, as [`UI_NAME`] keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PanelLayout {
    pub tree: PaneState,
    pub inspector: PaneState,
    pub bottom: PaneState,
}

impl PanelLayout {
    pub fn get(&self, pane: Pane) -> &PaneState {
        match pane {
            Pane::Tree => &self.tree,
            Pane::Inspector => &self.inspector,
            Pane::Bottom => &self.bottom,
        }
    }

    pub fn get_mut(&mut self, pane: Pane) -> &mut PaneState {
        match pane {
            Pane::Tree => &mut self.tree,
            Pane::Inspector => &mut self.inspector,
            Pane::Bottom => &mut self.bottom,
        }
    }

    /// The `panels` object of [`UI_NAME`] (and of the control channel's `ui.state`).
    pub fn panels_value(&self) -> Value {
        let mut panels = serde_json::Map::new();
        for pane in Pane::ALL {
            let s = self.get(pane);
            let mut v = json!({ "collapsed": s.collapsed });
            if let Some(size) = s.size {
                v[pane.size_key()] = json!(size.round());
            }
            panels.insert(pane.key().to_owned(), v);
        }
        Value::Object(panels)
    }

    /// The layout as it is stored.
    pub fn to_bytes(&self) -> Vec<u8> {
        let v = json!({ "schema": UI_SCHEMA, "panels": self.panels_value() });
        let mut s = serde_json::to_string_pretty(&v).unwrap_or_default();
        s.push('\n');
        s.into_bytes()
    }

    /// Reads a stored layout. Whatever is wrong with it is a problem to report, never a panic:
    /// a file that is not such a layout gives the default one; a value that is not what its
    /// key holds (a state that is not `true` or `false`, a size that is not a number of points
    /// from the panel's least size to [`MAX_SIZE`]) is left at its default. A panel or a value
    /// that is not there is the default, without a problem; other keys are ignored.
    pub fn parse(bytes: &[u8]) -> (PanelLayout, Vec<String>) {
        const DEFAULTS: &str = "the panels start as they do by default";
        let mut layout = PanelLayout::default();
        let mut problems = Vec::new();
        if bytes.len() > MAX_UI_BYTES {
            problems.push(format!(
                "the panel layout ({UI_NAME}) is larger than {MAX_UI_BYTES} bytes; {DEFAULTS}"
            ));
            return (layout, problems);
        }
        let v: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!(
                    "the panel layout ({UI_NAME}) is not valid JSON ({e}); {DEFAULTS}"
                ));
                return (layout, problems);
            }
        };
        if v["schema"] != UI_SCHEMA {
            problems.push(format!(
                "the panel layout ({UI_NAME}) is not a {UI_SCHEMA} file; {DEFAULTS}"
            ));
            return (layout, problems);
        }
        let panels = match v.get("panels") {
            None => return (layout, problems),
            Some(Value::Object(p)) => p,
            Some(_) => {
                problems.push(format!(
                    "the panel layout ({UI_NAME}) has a `panels` that is not an object; \
                     {DEFAULTS}"
                ));
                return (layout, problems);
            }
        };
        for pane in Pane::ALL {
            let Some(p) = panels.get(pane.key()) else {
                continue;
            };
            let name = pane.title().to_lowercase();
            if !p.is_object() {
                problems.push(format!(
                    "the panel layout's entry of the {name} is not an object; it starts as by \
                     default"
                ));
                continue;
            }
            let state = layout.get_mut(pane);
            match p.get("collapsed") {
                None => {}
                Some(Value::Bool(b)) => state.collapsed = *b,
                Some(x) => problems.push(format!(
                    "the panel layout's `collapsed` of the {name} is {x}, not true or false; the \
                     {name} starts open"
                )),
            }
            let key = pane.size_key();
            let min = pane.min_size();
            match p.get(key) {
                None => {}
                Some(x) => match x.as_f64() {
                    Some(f) if f.is_finite() && f >= f64::from(min) && f <= f64::from(MAX_SIZE) => {
                        state.size = Some(f as f32);
                    }
                    _ => problems.push(format!(
                        "the panel layout's {key} of the {name} is {x}, not a number of points \
                         from {min} to {MAX_SIZE}; the {name} starts at its default {key}"
                    )),
                },
            }
        }
        (layout, problems)
    }
}

/// What the shell keeps of the panels between frames.
#[derive(Debug, Default)]
pub(crate) struct Panes {
    pub layout: PanelLayout,
    /// The layout as the settings store last took it (or gave it), so it is written only when
    /// it changed.
    stored: Option<PanelLayout>,
    /// The newest error the bottom panel has seen (a message's `seq`).
    seen_error: Option<u64>,
    /// A calculation of the active setup ended with a blocking finding: the bottom panel opens
    /// on this tab when it is collapsed.
    pub open_on: Option<BottomTab>,
    /// The open panels' sizes last frame (`None` while collapsed), and whether one changed
    /// while the pointer was down (a drag of its edge).
    last: [Option<f32>; 3],
    dragged: bool,
    /// The bottom panel was drawn one line high this frame ([`Shell::bottom_one_line`]): its
    /// height is not one the user gave it.
    pub bottom_line: bool,
}

/// The frame of a collapsed side panel's strip: the panel's colour, a narrow margin.
pub(crate) fn strip_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::color::PANEL)
        .inner_margin(egui::Margin::symmetric(2, theme::space::S as i8))
}

/// The size of `rect` along `pane`'s axis, when it was drawn.
fn size_along(pane: Pane, rect: egui::Rect) -> Option<f32> {
    let s = match pane {
        Pane::Tree | Pane::Inspector => rect.width(),
        Pane::Bottom => rect.height(),
    };
    (s.is_finite() && s > 0.0).then_some(s)
}

impl Shell {
    /// The panels' collapsed states and the sizes the user gave them.
    pub fn panel_layout(&self) -> PanelLayout {
        self.panes.layout
    }

    pub fn is_collapsed(&self, pane: Pane) -> bool {
        self.panes.layout.get(pane).collapsed
    }

    /// Collapses or expands `pane` (its button, strip or key) and stores the layout.
    pub fn set_collapsed(&mut self, pane: Pane, collapsed: bool) {
        if self.is_collapsed(pane) == collapsed {
            return;
        }
        // The size it was open at, kept for when it opens again.
        if collapsed && let Some(s) = self.drawn_size(pane) {
            self.panes.layout.get_mut(pane).size = Some(s.round());
        }
        self.panes.layout.get_mut(pane).collapsed = collapsed;
        self.store_layout();
        self.repaint = true;
    }

    /// Expands `pane` when it is collapsed: something was asked to be shown in it.
    pub(crate) fn expand(&mut self, pane: Pane) {
        self.set_collapsed(pane, false);
    }

    /// Shows a tab of the bottom panel, opening the panel when it is collapsed.
    pub(crate) fn show_tab(&mut self, tab: BottomTab) {
        self.bottom = tab;
        self.expand(Pane::Bottom);
    }

    /// The size `pane` was drawn at last frame, while it was open.
    fn drawn_size(&self, pane: Pane) -> Option<f32> {
        if self.is_collapsed(pane) || (pane == Pane::Bottom && self.panes.bottom_line) {
            return None;
        }
        let r = self.regions;
        let rect = match pane {
            Pane::Tree => r.left,
            Pane::Inspector => r.inspector,
            Pane::Bottom => r.bottom,
        };
        size_along(pane, rect)
    }

    /// The size an open `pane` starts at: the one the user gave it, else the window's default.
    pub(crate) fn pane_default(&self, pane: Pane, default: f32) -> f32 {
        self.panes.layout.get(pane).size.unwrap_or(default)
    }

    /// Reads the panel layout (first frame); a problem with it is a start-up notice, and the
    /// panels start as much as could be read.
    pub(crate) fn load_layout(&mut self) {
        let Some(s) = &self.files.settings else {
            return;
        };
        match s.load(UI_NAME) {
            Ok(None) => {}
            Ok(Some(bytes)) => {
                let (layout, problems) = PanelLayout::parse(&bytes);
                self.panes.layout = layout;
                self.panes.stored = Some(layout);
                for p in problems {
                    self.notice(p);
                }
            }
            Err(e) => self.notice(format!(
                "the panel layout ({UI_NAME}) cannot be read ({e}); the panels start as they do \
                 by default"
            )),
        }
    }

    /// Writes the panel layout when it changed; a failure is a warning, once for each layout
    /// that could not be written (the panels stay as they are until PathCraft closes).
    fn store_layout(&mut self) {
        let layout = self.panes.layout;
        if self.panes.stored == Some(layout) {
            return;
        }
        let Some(s) = self.files.settings.as_mut() else {
            return;
        };
        self.panes.stored = Some(layout);
        if let Err(e) = s.store(UI_NAME, &layout.to_bytes()) {
            self.msgs.push(
                Severity::Warning,
                code::LAYOUT_NOT_SAVED,
                format!("the panel layout cannot be saved: {e}"),
                None,
                None,
            );
        }
    }

    /// After the panels were drawn: the sizes the user dragged them to are kept once the
    /// pointer is released (a window that grows or shrinks changes none), and the bottom panel
    /// opens on a blocking finding or a new error while it is collapsed.
    pub(crate) fn panels_after_frame(&mut self, ctx: &egui::Context) {
        // A tab chosen or a calculation finished in this frame changes the bottom panel's
        // height (M2l.2): drawn again at once.
        if self.panes.bottom_line != (!self.is_collapsed(Pane::Bottom) && self.bottom_one_line()) {
            ctx.request_repaint();
        }
        let (down, released) = ctx.input(|i| (i.pointer.any_down(), i.pointer.any_released()));
        let now = Pane::ALL.map(|p| self.drawn_size(p));
        for (n, l) in now.iter().zip(self.panes.last) {
            if down && n.is_some() && l.is_some() && *n != l {
                self.panes.dragged = true;
            }
        }
        self.panes.last = now;
        if self.panes.dragged && (released || !down) {
            self.panes.dragged = false;
            for (pane, size) in Pane::ALL.into_iter().zip(now) {
                if let Some(s) = size {
                    self.panes.layout.get_mut(pane).size = Some(s.round());
                }
            }
            self.store_layout();
        }

        let error = self.msgs.newest_error();
        let new_error = error > self.panes.seen_error;
        self.panes.seen_error = error;
        let blocking = self.panes.open_on.take();
        if !self.is_collapsed(Pane::Bottom) {
            return;
        }
        let tab = blocking.or(new_error.then_some(BottomTab::Messages));
        if let Some(tab) = tab {
            self.show_tab(tab);
        }
    }

    /// The button that collapses `pane`, at the end of its title row.
    fn collapse_button(&mut self, ui: &mut Ui, pane: Pane) {
        let (icon, _) = pane.chevrons();
        let label = pane.collapse_label();
        let what = match pane {
            Pane::Bottom => "Collapses the bottom panel to its tabs",
            _ => "Collapses the panel to a strip at the window's edge",
        };
        let tip = crate::actions::with_shortcut(
            ui.ctx(),
            &format!("{what}, to give the 3D view room (runs no command)"),
            label,
        );
        if ui
            .add(ActionButton::icon_only(icon, label).small())
            .on_hover_text(tip)
            .clicked()
        {
            self.set_collapsed(pane, true);
        }
    }

    /// The bottom panel collapsed: its button that opens it again.
    fn expand_bottom_button(&mut self, ui: &mut Ui) {
        let (_, icon) = Pane::Bottom.chevrons();
        let tip = crate::actions::with_shortcut(
            ui.ctx(),
            "Opens the bottom panel on the tab it showed (runs no command)",
            EXPAND_BOTTOM,
        );
        if ui
            .add(ActionButton::icon_only(icon, EXPAND_BOTTOM).small())
            .on_hover_text(tip)
            .clicked()
        {
            self.set_collapsed(Pane::Bottom, false);
        }
    }

    /// The bottom panel's row of tabs, with its collapse or expand button at the right. A tab
    /// clicked shows it, and opens the panel when it is collapsed; while it is collapsed no tab
    /// is marked as shown.
    pub(crate) fn bottom_tabs(&mut self, ui: &mut Ui) {
        let collapsed = self.is_collapsed(Pane::Bottom);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for tab in BottomTab::ALL {
                let badge = (tab == BottomTab::Messages)
                    .then(|| self.messages_badge())
                    .flatten();
                let shown = !collapsed && self.bottom == tab;
                let r = theme::tab(ui, shown, tab.label(), badge);
                let r = if tab == BottomTab::Messages {
                    r.on_hover_text(self.messages_counts_text())
                } else {
                    r
                };
                if r.clicked() {
                    self.show_tab(tab);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if collapsed {
                    self.expand_bottom_button(ui);
                } else {
                    self.collapse_button(ui, Pane::Bottom);
                }
            });
        });
    }

    /// An open side panel's title row: its heading, and the button that collapses it.
    pub(crate) fn side_header(&mut self, ui: &mut Ui, pane: Pane) {
        ui.horizontal(|ui| {
            theme::heading(ui, pane.title());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.collapse_button(ui, pane);
            });
        });
        ui.add_space(theme::space::XS);
    }

    /// A collapsed side panel: one strip, the button that expands it, with the chevron, the
    /// panel's icon and its title running down.
    pub(crate) fn collapsed_ui(&mut self, ui: &mut Ui, pane: Pane) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click());
        let label = pane.expand_label();
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if response.hovered() {
                painter.rect_filled(
                    rect,
                    egui::CornerRadius::same(theme::RADIUS),
                    theme::color::RIBBON,
                );
            }
            let fg = if response.hovered() {
                theme::color::HEADING
            } else {
                theme::color::LABEL
            };
            let side = theme::size::ICON;
            let cx = rect.center().x;
            let mut y = rect.top() + theme::space::XS;
            let (_, chevron) = pane.chevrons();
            chevron.paint(
                painter,
                egui::Rect::from_min_size(egui::pos2(cx - side / 2.0, y), egui::Vec2::splat(side)),
                fg,
            );
            y += side + theme::space::M;
            pane.icon().paint(
                painter,
                egui::Rect::from_min_size(egui::pos2(cx - side / 2.0, y), egui::Vec2::splat(side)),
                fg,
            );
            y += side + theme::space::M;
            // The title, turned a quarter clockwise: it reads from the top down.
            let galley = painter.layout_no_wrap(
                pane.title().to_owned(),
                egui::FontId::proportional(theme::size::BODY),
                fg,
            );
            let h = galley.size().y;
            if y + galley.size().x <= rect.bottom() {
                painter.add(
                    egui::epaint::TextShape::new(egui::pos2(cx + h / 2.0, y), galley, fg)
                        .with_angle(std::f32::consts::FRAC_PI_2),
                );
            }
        }
        let what = match pane {
            Pane::Tree => "Opens the job tree again",
            _ => "Opens the inspector again",
        };
        let tip = crate::actions::with_shortcut(
            ui.ctx(),
            &format!("{what}, at the width it had (runs no command)"),
            label,
        );
        if response.on_hover_text(tip).clicked() {
            self.set_collapsed(pane, false);
        }
    }
}

#[cfg(test)]
mod tests;
