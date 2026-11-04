//! The ribbon (architecture §9.1, D42): tabs, the strip beside them that stays visible on every
//! tab (Calculate all, job status) and each tab's actions in labelled groups.
//! What the actions report goes to the Messages tab ([`crate::messages`]).
//!
//! Each tab is a row of groups ([`theme::ribbon_group`]): a group's main action is a large
//! button with its icon above the text, the rest are small buttons stacked beside it. The
//! leftmost large button of a tab is its entry point ([`entry_point`]): the action a user
//! starts the tab with. Every button runs registry commands or runs none; its tooltip names
//! the action and says in plain words what it does ([`what`]), why it is disabled (when it
//! is), its keys, and last, dimmed, its commands (from [`crate::actions`], the table the UI
//! tests check every action against; D60 keeps them visible).
//!
//! The ribbon is slim (M2b.19): its file buttons are the dialog ones (Open…, Save as…,
//! Import part…, Export G-code…); a typed path is a field in a popover behind
//! *Type a path…* ([`path_popover`]) beside them, with the button that uses it, so agents and
//! tests still type into "Job file", "Part file" and "Output file". One action has one name
//! (the 3D view's Simulate, the program node's "Open the Verify tab"), and one button is in the
//! accent at a time, the next step of the job's state ([`Shell::ribbon_primary`]).
//!
//! The groups ([`groups`]; each name is a label of its own):
//!
//! * Job: New (New job, the machine and name for it), File (Open… with the file dialog, Save,
//!   Save as…, Open recent, and *Type a path…* with the job file's path, Open and Save as),
//!   History (Undo, Redo), Setups (Add setup, Remove setup), Tools (Add tool, Show tool
//!   library), Preferences (Preferences…, the dialog of [`crate::prefs`]);
//! * Geometry: Import (Import part… with the file dialog, and *Type a path…* with the part
//!   file's path and Import part), Parts (where a part is moved, rotated, scaled and mirrored);
//! * Toolpaths: Add 2D, and Add 3D once the job format has 3D operations (one button per
//!   operation kind), Order (Move up, Move down, Remove operation), and Calculate (Calculate
//!   setup) while the job has more than one setup: with one, the strip's Calculate all is the
//!   same action;
//! * Simulation: Playback (Simulate), Verification (Open the Verify tab, and the setup's state);
//! * Export: Output (Export G-code… with the file dialog, and *Type a path…* with the
//!   program's path and Export G-code). Verifying a program from elsewhere is a CLI command
//!   (`pathcraft-cli verify`); the ribbon offers it once the app has it.

use crate::RibbonTab;
use crate::Shell;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::theme::Tone;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The room the strip's Calculate all (with its text or alone) and frame take beside the job
/// status, in points.
const STRIP_CONTROLS: f32 = 160.0;

/// The Job tab's button that shows the user's tool library in the job tree; it runs nothing.
pub const SHOW_LIBRARY: &str = "Show tool library";
/// The least room for the job status, cut to it with the whole text in its tooltip.
const STRIP_STATUS_MIN: f32 = 120.0;

/// The operation kinds the Toolpaths tab adds, as the job format names them.
pub const OP_KINDS: [(&str, &str); 7] = [
    ("facing", "Add facing"),
    ("profile", "Add profile"),
    ("pocket", "Add pocket"),
    ("drill", "Add drill"),
    ("zlevel", "Add Z-level roughing"),
    ("dropcutter", "Add raster finishing"),
    ("waterline", "Add waterline"),
];

/// The operation kinds of the Add 3D group (M3.10); the others are in Add 2D.
pub const KINDS_3D: [&str; 3] = ["zlevel", "dropcutter", "waterline"];

/// The button beside a dialog button that opens the popover with a typed path's field
/// ([`path_popover`], M2b.19).
pub const TYPE_PATH: &str = "Type a path…";

/// The fields and buttons inside the popovers of [`TYPE_PATH`], with their tab: shown only
/// while the popover is open (the UI harness opens it to reach them).
pub const IN_POPOVER: [(RibbonTab, &str); 7] = [
    (RibbonTab::Job, "Job file"),
    (RibbonTab::Job, "Open"),
    (RibbonTab::Job, "Save as"),
    (RibbonTab::Geometry, "Part file"),
    (RibbonTab::Geometry, "Import part"),
    (RibbonTab::Export, "Output file"),
    (RibbonTab::Export, "Export G-code"),
];

/// The Simulation tab's playback: the 3D view's Simulate, under the same name (M2b.19).
pub const SIMULATE: &str = "Simulate";

/// The ribbon's buttons that may be on screen twice, one action under one name in two
/// places: Simulate (the 3D view's) and "Open the Verify tab" (the program node's).
pub const SHOWN_TWICE: [&str; 2] = [SIMULATE, crate::editors::SHOW_REPORT];

/// The entry point of a tab: its leftmost large button, the action a user starts it with (the
/// UI tests check that it is).
#[cfg(test)]
pub fn entry_point(tab: RibbonTab) -> &'static str {
    match tab {
        RibbonTab::Job => "New job",
        RibbonTab::Geometry => "Import part…",
        RibbonTab::Toolpaths => "Add facing",
        RibbonTab::Simulation => SIMULATE,
        RibbonTab::Export => "Export G-code…",
    }
}

/// The names of a tab's groups, left to right, for a job of `setups` setups: Add 3D only
/// while there are 3D kinds, Calculate only with more than one setup (with one, the strip's
/// Calculate all calculates it: one action, one name).
pub fn groups(tab: RibbonTab, setups: usize) -> Vec<&'static str> {
    match tab {
        RibbonTab::Job => vec!["New", "File", "History", "Setups", "Tools", "Preferences"],
        RibbonTab::Geometry => vec!["Import", "Parts"],
        RibbonTab::Toolpaths => {
            let mut g = vec!["Add 2D"];
            if OP_KINDS.iter().any(|(k, _)| KINDS_3D.contains(k)) {
                g.push("Add 3D");
            }
            g.push("Order");
            if setups > 1 {
                g.push("Calculate");
            }
            g
        }
        RibbonTab::Simulation => vec!["Playback", "Verification"],
        RibbonTab::Export => vec!["Output"],
    }
}

/// The icon of a ribbon or strip button, by its label.
pub(crate) fn action_icon(label: &str) -> Option<Icon> {
    Some(match label {
        "New job" => Icon::NewJob,
        "Open" | "Open…" => Icon::Open,
        "Save" => Icon::Save,
        "Save as" | "Save as…" => Icon::SaveAs,
        "Undo" => Icon::Undo,
        "Redo" => Icon::Redo,
        "Add setup" => Icon::AddSetup,
        "Remove setup" => Icon::RemoveSetup,
        "Add tool" => Icon::Tool,
        SHOW_LIBRARY => Icon::Library,
        crate::prefs::PREFERENCES => Icon::Preferences,
        "Import part" | "Import part…" => Icon::Import,
        "Show parts" => Icon::Part,
        "Add facing" => Icon::Facing,
        "Add profile" => Icon::Profile,
        "Add pocket" => Icon::Pocket,
        "Add drill" => Icon::Drill,
        "Add Z-level roughing" => Icon::ZLevel,
        "Add raster finishing" => Icon::Raster,
        "Add waterline" => Icon::Waterline,
        "Move up" => Icon::MoveUp,
        "Move down" => Icon::MoveDown,
        "Remove operation" => Icon::Remove,
        "Calculate setup" | "Calculate all" => Icon::Calculate,
        SIMULATE => Icon::Simulate,
        crate::editors::SHOW_REPORT => Icon::Report,
        "Export G-code" | "Export G-code…" => Icon::Export,
        _ => return None,
    })
}

/// What a ribbon or strip button does, in plain words, for its tooltip (the start screen's
/// buttons too).
pub fn what(label: &str) -> Option<&'static str> {
    Some(match label {
        "New job" => "Starts an empty job for the machine chosen beside it",
        "Open…" => "Opens a job file chosen in the file dialog",
        "Open" => "Opens the job file at the path typed above",
        "Open recent" => "Opens a job or imports a part from the files used last",
        "Save" => "Saves the job to its file",
        "Save as" => "Saves the job to the path typed above",
        "Save as…" => "Saves the job to a file chosen in the file dialog",
        TYPE_PATH => "Shows a field to type or paste a file's path, instead of the file dialog",
        "Undo" => "Takes back the last edit of the job",
        "Redo" => "Makes the last edit taken back again",
        "Add setup" => "Opens the editor of a new setup in the inspector",
        "Remove setup" => "Removes the active setup and its operations",
        "Add tool" => "Opens the editor of a new tool of the job in the inspector",
        SHOW_LIBRARY => {
            "Shows your tool library in the job tree: select a tool there to copy it into the job"
        }
        crate::prefs::PREFERENCES => {
            "Opens the preferences: when tooltips show, the machine and material of a new job, \
             and the folders the file dialogs start in"
        }
        "Import part…" => "Reads a part file chosen in the file dialog and adds it to the job",
        "Import part" => "Reads the part file at the path typed above and adds it to the job",
        "Show parts" => {
            "Selects the job's parts in the job tree: select one to move, rotate, scale or \
             mirror it in the inspector"
        }
        "Add facing" => "Opens the editor of a new facing operation: flattens the stock's top",
        "Add profile" => {
            "Opens the editor of a new profile operation: cuts along a contour of the drawing"
        }
        "Add pocket" => {
            "Opens the editor of a new pocket operation: clears the area inside a contour"
        }
        "Add drill" => "Opens the editor of a new drill operation: drills the drawing's holes",
        "Add Z-level roughing" => {
            "Opens the editor of a new Z-level roughing: clears the stock around a 3D part, \
             level by level"
        }
        "Add raster finishing" => {
            "Opens the editor of a new raster finishing: parallel passes over a 3D surface"
        }
        "Add waterline" => {
            "Opens the editor of a new waterline: passes along the level contours of a 3D part"
        }
        "Move up" => "Runs the selected operation one place earlier",
        "Move down" => "Runs the selected operation one place later",
        "Remove operation" => "Removes the selected operation",
        "Calculate setup" => {
            "Makes the active setup's toolpaths and G-code and checks them in the verifier"
        }
        "Calculate all" => {
            "Makes every setup's toolpaths and G-code and checks them in the verifier"
        }
        SIMULATE => {
            "Plays the active setup's program back in the 3D view, cutting the stock as the \
             verifier does"
        }
        crate::editors::SHOW_REPORT => {
            "Shows the active setup's findings in the bottom panel's Verify tab"
        }
        "Export G-code…" => {
            "Writes the active setup's G-code to a file chosen in the file dialog, only if the \
             verifier passes it"
        }
        "Export G-code" => {
            "Writes the active setup's G-code to the path typed above, only if the verifier \
             passes it"
        }
        // The start screen (M2b.5).
        "Start a new job" => "Starts an empty job for the machine chosen in the Job tab",
        "Open a job…" => "Opens a job file chosen in the file dialog",
        "Import a part…" => "Starts a new job with a part file chosen in the file dialog",
        _ => return None,
    })
}

/// Where the ribbon keeps the accent button of this frame's state ([`Shell::ribbon_primary`]).
fn primary_id() -> egui::Id {
    egui::Id::unique("pathcraft_ribbon_primary")
}

/// Where the ribbon notes the buttons it drew in the accent this frame.
fn drawn_primary_id() -> egui::Id {
    egui::Id::unique("pathcraft_ribbon_drawn_primary")
}

/// The buttons the ribbon and the strip drew in the accent in the last frame, by label: at
/// most one (M2b.19; the UI tests check it).
#[cfg(test)]
pub fn drawn_primaries(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp(drawn_primary_id()))
        .unwrap_or_default()
}

/// The tone of the ribbon button `label` this frame: the accent for the state's next step
/// ([`Shell::ribbon_primary`]).
fn tone(ui: &Ui, label: &str) -> Tone {
    let primary: Option<&'static str> = ui.data(|d| d.get_temp(primary_id())).flatten();
    if primary == Some(label) {
        Tone::Primary
    } else {
        Tone::Normal
    }
}

/// The button of a ribbon or strip action, with its icon.
pub(crate) fn action_button(label: &str) -> ActionButton<'_> {
    let b = ActionButton::new(label);
    match action_icon(label) {
        Some(i) => b.icon(i),
        None => b,
    }
}

/// How a ribbon button is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    /// The main action of a group: the icon above the text, the group's full height.
    Large,
    /// The rest: the icon before the text, stacked in a column of the group.
    Small,
    /// A button of the strip: the icon before the text, at the size of the tabs beside it.
    Strip,
    /// A button in a [`path_popover`]: small, with its text at every window width.
    Popover,
}

/// The tooltip of a ribbon button: the action's name, what it does in plain words, why it is
/// disabled (when it is), its keys, and last, smaller and dimmed, the commands it runs or that
/// it runs none (D60 keeps them visible).
pub(crate) fn hover_ui(ui: &mut Ui, label: &str, disabled: Option<&str>) {
    ui.set_max_width(340.0);
    ui.label(
        egui::RichText::new(label)
            .strong()
            .color(theme::color::HEADING),
    );
    if let Some(w) = what(label) {
        ui.label(w);
    }
    if let Some(why) = disabled {
        theme::status(ui, theme::Severity::Warning, why);
    }
    crate::shortcuts::hover_extra(ui, label);
    ui.label(
        egui::RichText::new(runs(label))
            .monospace()
            .size(theme::size::SMALL)
            .color(theme::color::HINT),
    );
}

/// The commands a ribbon button runs, as its tooltip names them.
pub fn runs(label: &str) -> String {
    crate::actions::tooltip(label).unwrap_or_else(|| "Runs no command".to_owned())
}

/// A ribbon button, disabled with a reason, its tooltip from [`hover_ui`]; in the accent when
/// `tone` says so and it is enabled (a disabled button is never in the accent, review R4).
/// True when clicked.
pub(crate) fn ribbon_button_tone(
    ui: &mut Ui,
    label: &str,
    size: Size,
    tone: Tone,
    enabled: Result<(), &str>,
) -> bool {
    let tone = if enabled.is_ok() { tone } else { Tone::Normal };
    if tone == Tone::Primary {
        ui.data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<String>>(drawn_primary_id())
                .push(label.to_owned());
        });
    }
    // Below 1100 px the ribbon shows icons alone; the tooltip names the action (M2b.8).
    let b = match action_icon(label) {
        Some(icon) if size != Size::Popover && theme::ribbon_compact(ui.ctx()) => {
            ActionButton::icon_only(icon, label)
        }
        _ => action_button(label),
    }
    .tone(tone);
    let b = match size {
        Size::Large => b.large().min_height(theme::size::RIBBON),
        Size::Small | Size::Popover => b.small(),
        Size::Strip => b,
    };
    let r = ui.add_enabled(enabled.is_ok(), b);
    let r = match enabled {
        Ok(()) => r.on_hover_ui(|ui| hover_ui(ui, label, None)),
        Err(why) => r.on_disabled_hover_ui(|ui| hover_ui(ui, label, Some(why))),
    };
    r.clicked()
}

/// A ribbon button, in the accent when it is the state's next step ([`ribbon_button_tone`]).
pub(crate) fn ribbon_button(
    ui: &mut Ui,
    label: &str,
    size: Size,
    enabled: Result<(), &str>,
) -> bool {
    let tone = tone(ui, label);
    ribbon_button_tone(ui, label, size, tone, enabled)
}

/// A width in the ribbon: three fifths of it below 1100 px.
pub(crate) fn compact_width(ui: &Ui, width: f32) -> f32 {
    if theme::ribbon_compact(ui.ctx()) {
        (width * 0.6).round()
    } else {
        width
    }
}

/// A labelled text field on a line of its own, in a column of a ribbon group; below 1100 px
/// ([`theme::ribbon_compact`]) narrower, as the ribbon's buttons are.
pub(crate) fn field_line(ui: &mut Ui, label: &str, text: &mut String, width: f32) {
    ui.horizontal(|ui| {
        theme::labelled_text_edit(ui, label, text, compact_width(ui, width));
    });
}

/// The width of a typed path's field in its popover.
const PATH_FIELD: f32 = 320.0;

/// *Type a path…* (M2b.19): a small button beside a dialog button, and the popover it opens
/// under itself with a hint, the field labelled `label` for the path in `path`, and under it
/// the buttons `add` draws, which use the path (trimmed). The popover stays open while the
/// user types in it; it closes on a click outside it, on Escape, and once one of its buttons
/// ran (`add` returned true).
pub(crate) fn path_popover(
    ui: &mut Ui,
    label: &str,
    path: &mut String,
    add: impl FnOnce(&mut Ui, &str) -> bool,
) {
    let r = ui
        .add(ActionButton::new(TYPE_PATH).small())
        .on_hover_ui(|ui| hover_ui(ui, TYPE_PATH, None));
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::S;
            theme::hint_line(ui, "Type or paste the file's whole path");
            ui.horizontal(|ui| {
                theme::labelled_text_edit(ui, label, path, PATH_FIELD);
            });
            let typed = path.trim().to_owned();
            let ran = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XS;
                    add(ui, &typed)
                })
                .inner;
            if ran {
                ui.close();
            }
        });
}

impl Shell {
    /// The ribbon, [`theme::size::RIBBON_PANEL`] high whatever it shows (M2b.8): the row of
    /// tabs with the strip, and the selected tab's groups in one row that never wraps. Below
    /// 1100 px the buttons show icons alone; a row still too wide for the window scrolls
    /// sideways rather than growing.
    pub(crate) fn ribbon_ui(&mut self, ui: &mut Ui) {
        // The one button in the accent this frame (M2b.19), and none drawn so far (the frame
        // may draw the ribbon twice, the second time with icons alone).
        let primary = self.ribbon_primary();
        ui.data_mut(|d| {
            d.insert_temp(primary_id(), primary);
            d.insert_temp(drawn_primary_id(), Vec::<String>::new());
        });
        let width = ui.available_width();
        // Icons alone below 1100 px, and where the tab's groups with their texts were found
        // too wide for the window (their width is remembered from the last frame that drew
        // them with texts). Decided again after the tabs, which may select another tab.
        let decide = |ui: &Ui, tab: RibbonTab| {
            let id = ui.scope_id().with(("ribbon_labelled_width", tab.label()));
            let natural: Option<f32> = ui.data(|d| d.get_temp(id));
            let compact = theme::narrow(ui.ctx()) || natural.is_some_and(|w| w > width);
            theme::set_ribbon_compact(ui.ctx(), compact);
            (id, natural, compact)
        };
        decide(ui, self.ribbon);
        ui.allocate_ui_with_layout(
            egui::vec2(width, theme::size::TAB_ROW),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_height(theme::size::TAB_ROW);
                theme::tabs(ui, &mut self.ribbon, &RibbonTab::ALL, RibbonTab::label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.strip_ui(ui);
                });
            },
        );
        let (id, natural, compact) = decide(ui, self.ribbon);
        ui.add_space(theme::space::XS);
        let row = egui::ScrollArea::horizontal()
            .id_salt(("ribbon_row", self.ribbon.label()))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::M;
                    match self.ribbon {
                        RibbonTab::Job => self.job_tab(ui),
                        RibbonTab::Geometry => self.geometry_tab(ui),
                        RibbonTab::Toolpaths => self.toolpaths_tab(ui),
                        RibbonTab::Simulation => self.simulation_tab(ui),
                        RibbonTab::Export => self.export_tab(ui),
                    }
                });
            });
        if !compact {
            let needed = row.content_size.x;
            if natural != Some(needed) {
                ui.data_mut(|d| d.insert_temp(id, needed));
            }
            if needed > row.inner_rect.width() + 0.5 {
                // Drawn again at once with icons alone.
                ui.ctx()
                    .request_discard("the ribbon's groups do not fit with their texts");
            }
        }
    }

    /// The ribbon's one button in the accent (M2b.19, review R4): the next step of the job's
    /// state. New job while no job is open; Import part… while the job has no part; the
    /// strip's Calculate all while an enabled operation is out of date (or not calculated) and
    /// a calculation could change that (not one that failed with nothing changed since);
    /// Export G-code… once the active setup's program passed verification and nothing is out
    /// of date. None in between (a job without a setup or an operation: the 3D view's empty
    /// state names the step). The button is drawn in the accent only while it is enabled.
    pub fn ribbon_primary(&self) -> Option<&'static str> {
        let Some(job) = &self.ws.job else {
            return Some("New job");
        };
        if job.ids("parts").is_empty() {
            return Some("Import part…");
        }
        let (stale, _) = self.out_of_date();
        if stale > self.failed_ops() {
            return Some("Calculate all");
        }
        if stale == 0 && self.export_lock().is_none() {
            return Some("Export G-code…");
        }
        None
    }

    /// The strip beside the tabs (§9.1), visible on every tab, at the right end of the tab
    /// row in a frame of its own: Calculate all and the job status, on one line; a status too
    /// long for the room left is cut, the whole of it in its tooltip. The active setup is
    /// chosen in the job tree (M2b.17, D56), which marks it.
    fn strip_ui(&mut self, ui: &mut Ui) {
        let (stale, all) = self.out_of_date();
        let (icon, color) = match (&self.ws.job, stale) {
            (None, _) => (Icon::Info, theme::color::HINT),
            // Up to date: the verdicts' colour, never a clean pass while warnings stand.
            (Some(_), 0) if all > 0 => {
                let s = self.job_verdict();
                (s.icon(), s.color())
            }
            (Some(_), 0) => (Icon::Info, theme::color::LABEL),
            (Some(_), _) if self.failed_ops() > 0 => (Icon::Error, theme::color::ERROR),
            (Some(_), _) => (Icon::OutOfDate, theme::color::WARNING),
        };
        let status = self.job_status();
        // What the tabs left, less Calculate all and the frame (as wide as they were last
        // frame).
        let id = ui.scope_id().with("strip_controls");
        let controls: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(STRIP_CONTROLS);
        let room = (ui.available_width() - controls).max(STRIP_STATUS_MIN);
        let mut status_left = 0.0;
        let frame = egui::Frame::new()
            .fill(theme::color::PANEL)
            .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
            .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
            .inner_margin(egui::Margin::symmetric(theme::space::M as i8, 2))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let enabled = match &self.ws.job {
                        None => Err("Open a job first"),
                        Some(_) if all == 0 => Err("The job has no enabled operations"),
                        Some(_) => Ok(()),
                    };
                    if ribbon_button(ui, "Calculate all", Size::Strip, enabled) {
                        let setups = self.setups.clone();
                        self.calculate(setups);
                    }
                    theme::divider(ui);
                    status_left = theme::status_fit(ui, icon, color, status, room).rect.left();
                });
            });
        // Everything before the status, and the frame's right margin and edge after it.
        let controls_now = status_left - frame.response.rect.left() + theme::space::M + 1.0;
        if (controls_now - controls).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, controls_now));
            ui.ctx().request_repaint();
        }
    }

    fn job_tab(&mut self, ui: &mut Ui) {
        let ids: Vec<String> = self
            .ws
            .machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        if self.ws.new_machine.is_empty()
            && let Some(first) = ids.first()
        {
            self.ws.new_machine = first.clone();
        }
        let has_job = if self.ws.job.is_some() {
            Ok(())
        } else {
            Err("Open a job first")
        };
        theme::ribbon_group(ui, "New", |ui| {
            let machine = if self.ws.new_machine.is_empty() {
                Err("The machine library is empty")
            } else {
                Ok(())
            };
            if ribbon_button(ui, "New job", Size::Large, machine) {
                self.new_job();
            }
            theme::ribbon_stack(ui, |ui| {
                // Below 1100 px without the name beside it, which is its tooltip and label.
                const MACHINE: &str = "Machine for a new job";
                let compact = theme::ribbon_compact(ui.ctx());
                let combo = if compact {
                    egui::ComboBox::from_id_salt(MACHINE)
                } else {
                    egui::ComboBox::from_label(MACHINE)
                };
                let r = combo
                    .selected_text(self.ws.new_machine.clone())
                    .width(compact_width(ui, 150.0))
                    .show_ui(ui, |ui| {
                        for id in &ids {
                            ui.selectable_value(&mut self.ws.new_machine, id.clone(), id);
                        }
                    })
                    .response;
                if compact {
                    let r = r.on_hover_text(MACHINE);
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, MACHINE)
                    });
                }
                field_line(ui, "Job name", &mut self.ws.new_name, 140.0);
            });
        });
        theme::ribbon_group(ui, "File", |ui| {
            // The native dialogs (M2b.5); a typed path is behind Type a path… (M2b.19).
            let dialog = self.dialog_ready();
            if ribbon_button(ui, "Open…", Size::Large, dialog) {
                self.open_dialog();
            }
            let has_path = match &self.ws.job {
                Some(j) if j.path.is_some() => Ok(()),
                Some(_) => Err("The job has no file yet: use Save as…"),
                None => Err("Open a job first"),
            };
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, "Save", Size::Small, has_path) {
                    self.save_job();
                }
                if ribbon_button(ui, "Save as…", Size::Small, has_job.and(dialog)) {
                    self.save_as_dialog();
                }
            });
            theme::ribbon_stack(ui, |ui| {
                self.recent_menu(ui);
                let mut path = std::mem::take(&mut self.ws.file_path);
                path_popover(ui, "Job file", &mut path, |ui, typed| {
                    let given = if typed.is_empty() {
                        Err("Type the job file's path first")
                    } else {
                        Ok(())
                    };
                    if ribbon_button(ui, "Open", Size::Popover, given) {
                        self.open_job_file(typed);
                        return true;
                    }
                    if ribbon_button(ui, "Save as", Size::Popover, has_job.and(given)) {
                        self.save_job_to(typed);
                        return true;
                    }
                    false
                });
                self.ws.file_path = path;
            });
        });
        theme::ribbon_group(ui, "History", |ui| {
            let undo = match &self.ws.job {
                Some(j) if !j.undo.is_empty() => Ok(()),
                _ => Err("Nothing to undo"),
            };
            let redo = match &self.ws.job {
                Some(j) if !j.redo.is_empty() => Ok(()),
                _ => Err("Nothing to redo"),
            };
            if ribbon_button(ui, "Undo", Size::Large, undo) {
                self.undo();
            }
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, "Redo", Size::Small, redo) {
                    self.redo();
                }
            });
        });
        theme::ribbon_group(ui, "Setups", |ui| {
            if ribbon_button(ui, "Add setup", Size::Large, has_job) {
                self.ws.forms.remove("new-setup");
                self.select(Selection::NewSetup);
            }
            let setup = match self.setup_index() {
                Some(_) => Ok(()),
                None => Err("Select a setup in the job tree first"),
            };
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, "Remove setup", Size::Small, setup) {
                    self.remove_setup();
                }
            });
        });
        theme::ribbon_group(ui, "Tools", |ui| {
            if ribbon_button(ui, "Add tool", Size::Large, has_job) {
                self.ws.forms.remove("new-tool");
                self.select(Selection::NewTool);
            }
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, SHOW_LIBRARY, Size::Small, has_job) {
                    self.show_library();
                }
            });
        });
        // The Preferences dialog (M2c.4), with or without a job.
        theme::ribbon_group(ui, "Preferences", |ui| {
            if ribbon_button(ui, crate::prefs::PREFERENCES, Size::Large, Ok(())) {
                self.open_prefs();
            }
        });
    }

    /// `job.new` or `job.open`; a different job starts with nothing calculated, and the
    /// messages about the job it replaced go to Earlier. False when the command failed (its
    /// error is in the Messages tab).
    pub(crate) fn open_job(&mut self, id: &str, params: Value) -> bool {
        self.begin(Scope::Job);
        self.open_job_in(id, params)
    }

    /// [`Shell::open_job`] within the action under way (an import or a drop that starts a
    /// job): what that action reported before stays.
    pub(crate) fn open_job_in(&mut self, id: &str, params: Value) -> bool {
        if self.act(id, params).is_none() {
            return false;
        }
        self.msgs.new_job();
        self.ws.calcs.clear();
        self.ws.fit_pending.clear();
        self.ws.last_result = None;
        self.ws.selection = Selection::None;

        self.ws.forms.clear();
        self.refresh();
        true
    }

    fn geometry_tab(&mut self, ui: &mut Ui) {
        theme::ribbon_group(ui, "Import", |ui| {
            let has_job = if self.ws.job.is_some() {
                Ok(())
            } else {
                Err("Open a job first")
            };
            // The native dialog (M2b.5); a typed path is behind Type a path… (M2b.19).
            let dialog = has_job.and(self.dialog_ready());
            if ribbon_button(ui, "Import part…", Size::Large, dialog) {
                self.import_dialog();
            }
            theme::ribbon_stack(ui, |ui| {
                let mut path = std::mem::take(&mut self.ws.import_path);
                path_popover(ui, "Part file", &mut path, |ui, typed| {
                    let ok = match (&self.ws.job, typed.is_empty()) {
                        (None, _) => Err("Open a job first"),
                        (_, true) => Err("Type the part file's path first"),
                        _ => Ok(()),
                    };
                    let clicked = ribbon_button(ui, "Import part", Size::Popover, ok);
                    if clicked {
                        self.import_into_job(typed);
                    }
                    clicked
                });
                self.ws.import_path = path;
                ui.checkbox(&mut self.ws.import_inch, "File in inches")
                    .on_hover_text("The file's lengths are inches (DXF and SVG often are)");
                theme::hint_line(ui, "STL, 3MF, STEP, DXF, SVG");
            });
        });
        theme::ribbon_group(ui, "Parts", |ui| {
            let parts = self
                .ws
                .job
                .as_ref()
                .map(|j| j.ids("parts").len())
                .unwrap_or(0);
            let any = if parts > 0 {
                Ok(())
            } else if self.ws.job.is_some() {
                Err("The job has no parts yet: import one")
            } else {
                Err("Open a job first")
            };
            if ribbon_button(ui, "Show parts", Size::Large, any) {
                self.expand(crate::panels::Pane::Tree);
                self.select(Selection::Parts);
            }
            theme::ribbon_stack(ui, |ui| {
                let n = match parts {
                    1 => "1 part".to_owned(),
                    n => format!("{n} parts"),
                };
                theme::label(ui, n);
                theme::hint_line(ui, "Move, rotate, scale, mirror: select a part,");
                theme::hint_line(ui, "then edit its transform in the inspector");
            });
        });
    }

    /// `part.import` reads the file and reports its hash and format; `job.edit` adds it to the
    /// job. False when either failed (the error is in the Messages tab). Within the action under
    /// way: its callers begin it ([`Shell::import_into_job`] an import, a drop its own).
    pub(crate) fn import_part_at(&mut self, path: &str) -> bool {
        match self.read_part(path) {
            Some(v) => self.add_part(path, &v),
            None => false,
        }
    }

    /// `part.import`: reads the part file and reports its hash and format; `None` when it
    /// failed (the error is in the Messages tab). It needs no job.
    pub(crate) fn read_part(&mut self, path: &str) -> Option<Value> {
        let units = if self.ws.import_inch { "inch" } else { "mm" };
        self.act(
            "part.import",
            json!({ "path": path, "units_in_file": units }),
        )
    }

    /// `job.edit`: adds the part `part.import` read (its result `v`) to the open job.
    pub(crate) fn add_part(&mut self, path: &str, v: &Value) -> bool {
        let units = if self.ws.import_inch { "inch" } else { "mm" };
        let sha = v["value"]["sha256"].as_str().unwrap_or_default().to_owned();
        // The format as `part.import` read it (`step` for a `.stp` file), never the extension:
        // the job format names formats, not extensions.
        let format = v["value"]["format"].as_str().unwrap_or_default().to_owned();
        let stem = path
            .rsplit(['/', '\\'])
            .next()
            .and_then(|n| n.rsplit_once('.').map(|(s, _)| s))
            .unwrap_or("part");
        let taken = self
            .ws
            .job
            .as_ref()
            .map(|j| j.ids("parts"))
            .unwrap_or_default();
        let base: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let base = if base.is_empty() {
            "part".to_owned()
        } else {
            base
        };
        let mut id = base.clone();
        let mut n = 2;
        while taken.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let part = json!({
            "id": id,
            "source": { "path": path, "sha256": sha, "format": format },
            "units_in_file": units,
        });
        let summary = format!("import part {id}");
        let added = self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "add", "path": "/parts/-", "value": part }],
                    "summary": summary,
                }),
            )
            .is_some();
        if added {
            self.ws.selection = Selection::Part(id);
        }
        added
    }

    fn toolpaths_tab(&mut self, ui: &mut Ui) {
        let setup = match (&self.ws.job, self.setup_index()) {
            (None, _) => Err("Open a job first"),
            (_, None) => Err("Add a setup first"),
            _ => Ok(()),
        };
        let add = |ui: &mut Ui, shell: &mut Shell, three_d: bool| {
            for (kind, label) in OP_KINDS {
                if KINDS_3D.contains(&kind) != three_d {
                    continue;
                }
                if ribbon_button(ui, label, Size::Large, setup) {
                    shell.ws.forms.remove("new-op");
                    shell.select(Selection::NewOp(kind.to_owned()));
                }
            }
        };
        theme::ribbon_group(ui, "Add 2D", |ui| add(ui, self, false));
        let setups = self.setups.len();
        if groups(RibbonTab::Toolpaths, setups).contains(&"Add 3D") {
            theme::ribbon_group(ui, "Add 3D", |ui| add(ui, self, true));
        }
        let selected = match (&self.ws.selection, &self.ws.job) {
            (Selection::Op(id), Some(j)) => j.find_op(id).map(|(s, o)| (id.clone(), s, o)),
            _ => None,
        };
        let len = selected
            .as_ref()
            .and_then(|(_, s, _)| self.ws.job.as_ref().map(|j| j.ops(*s).len()))
            .unwrap_or(0);
        let up = match &selected {
            None => Err("Select an operation first"),
            Some((_, _, 0)) => Err("It runs first already"),
            Some(_) => Ok(()),
        };
        let down = match &selected {
            None => Err("Select an operation first"),
            Some((_, _, o)) if o + 1 >= len => Err("It runs last already"),
            Some(_) => Ok(()),
        };
        let any = if selected.is_some() {
            Ok(())
        } else {
            Err("Select an operation first")
        };
        theme::ribbon_group(ui, "Order", |ui| {
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, "Move up", Size::Small, up)
                    && let Some((id, _, o)) = &selected
                {
                    self.begin(Scope::Edit(format!("op:{id}")));
                    self.edit("op.move", json!({ "id": id, "index": o.saturating_sub(1) }));
                }
                if ribbon_button(ui, "Move down", Size::Small, down)
                    && let Some((id, _, o)) = &selected
                {
                    self.begin(Scope::Edit(format!("op:{id}")));
                    self.edit("op.move", json!({ "id": id, "index": o + 1 }));
                }
                if ribbon_button(ui, "Remove operation", Size::Small, any)
                    && let Some((id, _, _)) = &selected
                {
                    self.remove_operation(id);
                }
            });
        });
        // With one setup the strip's Calculate all is this action: one name for it (M2b.19).
        if groups(RibbonTab::Toolpaths, setups).contains(&"Calculate") {
            theme::ribbon_group(ui, "Calculate", |ui| {
                if ribbon_button(ui, "Calculate setup", Size::Large, setup)
                    && let Some(id) = self.setup.clone()
                {
                    self.calculate(vec![id]);
                }
            });
        }
    }

    /// The Simulation tab: playback of the selected setup's program (the 3D view's Simulate,
    /// under its name) and where its verification report is (the program node's "Open the
    /// Verify tab", M2b.19).
    fn simulation_tab(&mut self, ui: &mut Ui) {
        theme::ribbon_group(ui, "Playback", |ui| {
            let ready = if self.view.has_path() {
                Ok(())
            } else {
                Err("Calculate the setup first")
            };
            if ribbon_button(ui, SIMULATE, Size::Large, ready) {
                self.start_playback();
            }
            theme::ribbon_stack(ui, |ui| {
                theme::hint_line(ui, "The bar at the foot of the 3D view:");
                theme::hint_line(ui, "the program by operation, play, step,");
                theme::hint_line(ui, "speed, and the simulated stock");
            });
        });
        theme::ribbon_group(ui, "Verification", |ui| {
            if ribbon_button(ui, crate::editors::SHOW_REPORT, Size::Large, Ok(())) {
                self.show_tab(crate::BottomTab::Verify);
            }
            theme::ribbon_stack(ui, |ui| {
                use theme::Severity;
                match self.export_block() {
                    None => {
                        let s = self.setup.as_deref().unwrap_or_default();
                        theme::status_line(ui, Severity::Ok, format!("Setup {s} verified"));
                    }
                    Some(b) => {
                        theme::status_line(ui, Severity::Info, b.why());
                    }
                }
                theme::hint_line(ui, "Every program is verified when it is calculated");
            });
        });
    }
}
