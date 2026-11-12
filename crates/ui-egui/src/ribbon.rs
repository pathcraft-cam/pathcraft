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
//! The ribbon holds buttons only (M2c.9): no text field, drop-down or checkbox on any tab, and
//! no note under or beside a button (M2d.3, the owner's UI review 3: they crowded it). What a
//! note said is in the button's tooltip: *New job*'s machine, *Import part…*'s formats and
//! units, what *Simulate*'s bar holds, that every program is verified when it is calculated.
//! A group's column beside its large button holds small buttons and states the user must see
//! (the setup's verification, the export state and what the last export wrote), nothing else.
//! No ribbon button only selects a node of the job tree (M2d.3: the tree does that): each runs
//! commands or opens an editor, a window or a tab of the bottom panel.
//! What a button would need typed or chosen is in the inspector: a new job is for the first
//! machine of the library, changed on the job tree's Machine node, and is named in the job's
//! inspector (nothing selected); a part is read in the units its file states (STL in mm) and
//! its units are changed in the part's inspector; a file is chosen in the file dialog (Open…,
//! Save as…, Import part…, Export G-code…), dropped onto the window or opened from the recent
//! files, never typed (the UI tests answer a fake dialog, `harness::FakeDialog`). One action
//! has one name (the 3D view's Simulate, the program node's "Open the Verify tab"), and one
//! button is in the accent at a time, the next step of the job's state
//! ([`Shell::ribbon_primary`], M2b.19).
//!
//! The groups ([`groups`]; each name is a label of its own):
//!
//! * Job: New (New job; the machine it is for in its tooltip), File (Open… with the file dialog, Save,
//!   Save as…, Open recent), History (Undo, Redo), Setups (Add setup, Remove setup), Tools
//!   (Add tool, Tool library…: the window of [`crate::tool_library`], M2d.8), Preferences (Preferences…, the dialog of [`crate::prefs`]);
//! * Geometry: Import (Import part… with the file dialog; the formats it reads in its
//!   tooltip), Arrange (Lay flat, Move / turn, then Turn 90° about X, Y and Z, Mirror in X and
//!   Y: the part selected in the job tree or the 3D view, each one `part.transform`,
//!   [`crate::arrange`]).
//!   A part is placed on the stock, moved and scaled in its inspector;
//! * Toolpaths: Add 2D, and Add 3D once the job format has 3D operations (one button per
//!   operation kind), and Calculate (Calculate setup) while the job has more than one setup:
//!   with one, the strip's Calculate all is the same action. The run order is the job tree's
//!   (M2c.7: an operation's row dragged, its bin, *Alt+Up*, *Alt+Down* and *Delete*), so the
//!   ribbon has no buttons for it;
//! * Simulation: Playback (Simulate), Verification (Open the Verify tab, and the setup's state);
//! * Export: Output (Export G-code… with the file dialog, the export state and what the last
//!   export wrote). Verifying a program from elsewhere is a CLI command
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

/// The start of *New job*'s note in its tooltip and description: "For generic-grbl-300x300"
/// (M2d.3; a line beside the button before).
pub const NEW_JOB_FOR: &str = "For ";

/// The Simulation tab's playback: the 3D view's Simulate, under the same name (M2b.19).
pub const SIMULATE: &str = "Simulate";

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
        RibbonTab::Geometry => vec!["Import", "Arrange"],
        RibbonTab::Toolpaths => {
            let mut g = vec!["Add 2D"];
            if OP_KINDS.iter().any(|(k, _)| KINDS_3D.contains(k)) {
                g.push("Add 3D");
            }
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
        "Open…" => Icon::Open,
        "Save" => Icon::Save,
        "Save as…" => Icon::SaveAs,
        "Undo" => Icon::Undo,
        "Redo" => Icon::Redo,
        "Add setup" => Icon::AddSetup,
        "Remove setup" => Icon::RemoveSetup,
        "Add tool" => Icon::Tool,
        crate::tool_library::OPEN => Icon::Library,
        crate::prefs::PREFERENCES => Icon::Preferences,
        "Import part…" => Icon::Import,
        crate::arrange::TURN_X => Icon::TurnX,
        crate::arrange::TURN_Y => Icon::TurnY,
        crate::arrange::TURN_Z => Icon::TurnZ,
        crate::arrange::MIRROR_X => Icon::MirrorX,
        crate::arrange::MIRROR_Y => Icon::MirrorY,
        crate::arrange::LAY_FLAT => Icon::LayFlat,
        crate::move_turn::MOVE_TURN => Icon::MoveTurn,
        "Add facing" => Icon::Facing,
        "Add profile" => Icon::Profile,
        "Add pocket" => Icon::Pocket,
        "Add drill" => Icon::Drill,
        "Add Z-level roughing" => Icon::ZLevel,
        "Add raster finishing" => Icon::Raster,
        "Add waterline" => Icon::Waterline,
        "Calculate setup" | "Calculate all" => Icon::Calculate,
        SIMULATE => Icon::Simulate,
        crate::editors::SHOW_REPORT => Icon::Report,
        "Export G-code…" => Icon::Export,
        _ => return None,
    })
}

/// What a ribbon or strip button does, in plain words, for its tooltip (the start screen's
/// buttons too).
pub fn what(label: &str) -> Option<&'static str> {
    if let Some(w) = crate::arrange::what(label) {
        return Some(w);
    }
    Some(match label {
        "New job" => {
            "Starts an empty job for the first machine of the library (or the preferences' \
             default machine); change the machine on the job tree's Machine node"
        }
        "Open…" => "Opens a job file chosen in the file dialog",
        "Open recent" => "Opens a job or imports a part from the files used last",
        "Save" => "Saves the job to its file",
        "Save as…" => "Saves the job to a file chosen in the file dialog",
        "Undo" => "Takes back the last edit of the job",
        "Redo" => "Makes the last edit taken back again",
        // What a setup is (owner review 2, point 2): a job of one shows none (M2c.10).
        "Add setup" => {
            "Opens the editor of a new setup in the inspector: another clamping of the stock \
             (the part turned over, another fixture) with its own stock, origin and operations. \
             A job of one setup shows these under the job, a job of two or more under each setup"
        }
        "Remove setup" => "Removes the active setup and its operations",
        "Add tool" => "Opens the editor of a new tool of the job in the inspector",
        crate::tool_library::OPEN => {
            "Opens your tool library: its tools, Add to job, their T numbers, and the library's \
             import and export"
        }
        crate::prefs::PREFERENCES => {
            "Opens the preferences: when tooltips show, the machine and material of a new job, \
             and the folders the file dialogs start in"
        }
        "Import part…" => {
            "Reads a part file chosen in the file dialog (STL, 3MF, STEP, DXF or SVG), in the \
             units the file states (STL in mm), and adds it to the job; a part's units, and \
             where it sits, are changed in its inspector"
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
        "Calculate setup" => {
            "Makes the active setup's toolpaths and G-code and checks them in the verifier"
        }
        "Calculate all" => {
            "Makes the job's toolpaths and G-code, every program of it, and checks them in the \
             verifier"
        }
        SIMULATE => {
            "Plays the program the 3D view shows back, cutting the stock as the verifier does; \
             the bar at the foot of the 3D view holds the program by operation, play, step, \
             speed and the simulated stock"
        }
        crate::editors::SHOW_REPORT => {
            "Shows the findings of the program the 3D view shows in the bottom panel's Verify \
             tab; every program is verified when it is calculated"
        }
        "Export G-code…" => {
            "Writes the G-code of the program the 3D view shows to a file chosen in the file \
             dialog, only if the verifier passes it"
        }
        // The start screen (M2b.5).
        "Start a new job" => {
            "Starts an empty job for the first machine of the library (or the preferences' \
             default machine); change the machine on the job tree's Machine node"
        }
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
}

/// The tooltip of a ribbon button: the action's name, what it does in plain words, why it is
/// disabled (when it is), its keys, and last, smaller and dimmed, the commands it runs or that
/// it runs none (D60 keeps them visible).
pub(crate) fn hover_ui(ui: &mut Ui, label: &str, disabled: Option<&str>) {
    hover_ui_note(ui, label, None, disabled);
}

/// [`hover_ui`] with `note` after what the button does: what it is for now (*New job*'s
/// machine), a note that stood beside the button before M2d.3.
fn hover_ui_note(ui: &mut Ui, label: &str, note: Option<&str>, disabled: Option<&str>) {
    ui.set_max_width(340.0);
    ui.label(
        egui::RichText::new(label)
            .strong()
            .color(theme::color::HEADING),
    );
    if let Some(w) = what(label) {
        ui.label(w);
    }
    if let Some(n) = note {
        ui.label(n);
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
    ribbon_button_note(ui, label, size, tone, enabled, None)
}

/// [`ribbon_button_tone`] with `note` in its tooltip after what it does ([`hover_ui_note`]).
/// What it does and the note are its accessibility description, so that a screen reader
/// reaches what the tooltip says (M2d.3).
fn ribbon_button_note(
    ui: &mut Ui,
    label: &str,
    size: Size,
    tone: Tone,
    enabled: Result<(), &str>,
    note: Option<&str>,
) -> bool {
    // In a region disabled while a long command runs (M2e.8), the reason is that command.
    let busy = (!ui.is_enabled())
        .then(|| crate::busy::reason(ui.ctx()))
        .flatten();
    let enabled = match (enabled, &busy) {
        (Ok(()), Some(why)) => Err(why.as_str()),
        (e, _) => e,
    };
    let tone = if enabled.is_ok() { tone } else { Tone::Normal };
    if tone == Tone::Primary {
        ui.data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<String>>(drawn_primary_id())
                .push(label.to_owned());
        });
    }
    // Below 1100 px the ribbon shows icons alone; the tooltip names the action (M2b.8).
    let b = match action_icon(label) {
        Some(icon) if theme::ribbon_compact(ui.ctx()) => ActionButton::icon_only(icon, label),
        _ => action_button(label),
    }
    .tone(tone);
    let b = match size {
        Size::Large => b.large().min_height(theme::size::RIBBON),
        Size::Small => b.small(),
        Size::Strip => b,
    };
    let r = ui.add_enabled(enabled.is_ok(), b);
    let described: Vec<&str> = [what(label), note].into_iter().flatten().collect();
    if !described.is_empty() {
        let text = described.join(" ");
        ui.ctx()
            .accesskit_node_builder(r.id, |node| node.set_description(text));
    }
    let r = match enabled {
        Ok(()) => r.on_hover_ui(|ui| hover_ui_note(ui, label, note, None)),
        Err(why) => r.on_disabled_hover_ui(|ui| hover_ui_note(ui, label, note, Some(why))),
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
                    // The groups' buttons wait while a long command runs; the tabs do not
                    // (M2e.8).
                    ui.add_enabled_ui(!self.busy(), |ui| match self.ribbon {
                        RibbonTab::Job => self.job_tab(ui),
                        RibbonTab::Geometry => self.geometry_tab(ui),
                        RibbonTab::Toolpaths => self.toolpaths_tab(ui),
                        RibbonTab::Simulation => self.simulation_tab(ui),
                        RibbonTab::Export => self.export_tab(ui),
                    });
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
        // While a long command runs, the status says what runs and for how long (M2e.8).
        let busy = self.busy_status();
        let (icon, color) = match busy {
            Some(_) => (Icon::Calculate, theme::color::LABEL),
            None => (icon, color),
        };
        let status = busy.clone().unwrap_or_else(|| self.job_status());
        let why = self.busy_reason();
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
                    let enabled = match (&self.ws.job, &why) {
                        (_, Some(why)) => Err(why.as_str()),
                        (None, _) => Err("Open a job first"),
                        (Some(_), _) if all == 0 => Err("The job has no enabled operations"),
                        (Some(_), _) => Ok(()),
                    };
                    if ribbon_button(ui, "Calculate all", Size::Strip, enabled) {
                        let setups = self.setups.clone();
                        self.calculate(setups);
                    }
                    theme::divider(ui);
                    if busy.is_some() {
                        ui.add(egui::Spinner::new().size(theme::size::ICON));
                    }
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
            // The machine a new job is for, in the tooltip (M2d.3): no choice here (M2c.9), the
            // Machine node changes it.
            let note = (!self.ws.new_machine.is_empty())
                .then(|| format!("{NEW_JOB_FOR}{}", self.ws.new_machine));
            let tone = tone(ui, "New job");
            if ribbon_button_note(ui, "New job", Size::Large, tone, machine, note.as_deref()) {
                self.new_job();
            }
        });
        theme::ribbon_group(ui, "File", |ui| {
            // The native dialogs (M2b.5); a path is never typed (M2c.9).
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
                if ribbon_button(ui, crate::tool_library::OPEN, Size::Small, Ok(())) {
                    self.open_library_window();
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
            // The native dialog (M2b.5); the part's units are its file's (STL: mm), changed in
            // the part's inspector (M2c.9).
            let dialog = has_job.and(self.dialog_ready());
            if ribbon_button(ui, "Import part…", Size::Large, dialog) {
                self.import_dialog();
            }
        });
        // The selected part turned, mirrored or laid flat (M2e.6, `crate::arrange`).
        theme::ribbon_group(ui, "Arrange", |ui| {
            use crate::arrange::*;
            let mut clicked = None;
            // Each button with why it cannot run, if it cannot.
            let mut button = |ui: &mut Ui, label: &'static str, why: Option<String>, size| {
                if ribbon_button(ui, label, size, why.as_deref().map_or(Ok(()), Err)) {
                    clicked = Some(label);
                }
            };
            button(
                ui,
                LAY_FLAT,
                self.arrange_why_not(LAY_FLAT).err(),
                Size::Large,
            );
            // The handles in the 3D view (M2e.7).
            let why = self.move_turn_why_not().err();
            button(ui, crate::move_turn::MOVE_TURN, why, Size::Large);
            theme::ribbon_stack(ui, |ui| {
                for label in [TURN_X, TURN_Y, TURN_Z] {
                    button(ui, label, self.arrange_why_not(label).err(), Size::Small);
                }
            });
            theme::ribbon_stack(ui, |ui| {
                for label in [MIRROR_X, MIRROR_Y] {
                    button(ui, label, self.arrange_why_not(label).err(), Size::Small);
                }
            });
            if let Some(label) = clicked {
                self.arrange(label);
            }
        });
    }

    /// `job.edit`: adds the part `part.import` read (its result `v`) to the open job, in the
    /// units it was read in (its part inspector changes them).
    pub(crate) fn add_part(&mut self, path: &str, v: &Value) -> bool {
        let units = v["value"]["units_in_file"]
            .as_str()
            .unwrap_or("mm")
            .to_owned();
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
            (_, None) => Err("Choose the stock and origin first"),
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
                Err("Calculate the program first")
            };
            if ribbon_button(ui, SIMULATE, Size::Large, ready) {
                self.start_playback();
            }
        });
        theme::ribbon_group(ui, "Verification", |ui| {
            if ribbon_button(ui, crate::editors::SHOW_REPORT, Size::Large, Ok(())) {
                self.show_tab(crate::BottomTab::Verify);
            }
            theme::ribbon_stack(ui, |ui| {
                use theme::Severity;
                match self.export_block() {
                    None => {
                        let text = match self.setup.as_deref() {
                            Some(s) if !self.quiet_setup() => format!("Setup {s} verified"),
                            _ => "Program verified".to_owned(),
                        };
                        theme::status_line(ui, Severity::Ok, text);
                    }
                    Some(b) => {
                        theme::status_line(ui, Severity::Info, b.why());
                    }
                }
            });
        });
    }
}
