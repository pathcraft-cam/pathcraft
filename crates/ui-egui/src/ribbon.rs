//! The ribbon (architecture §9.1, D42, D62): tabs (Job, Geometry, Toolpaths) and each tab's
//! tools in labelled groups. Calculating, simulating and exporting the selected setup's program
//! are the program bar's ([`crate::program_bar`], M2g.10).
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
//! units.
//! The ribbon holds tools and shows no state of the job (D62, M2f.1): no status line, verdict,
//! export state or last result in a group. The job's state only enables a tool (the reason in
//! its tooltip) and picks the one button in the accent. The job's status is the status bar's
//! ([`crate::status_bar`]), the program's state the program bar's and the Program row's. No ribbon button only selects a node of the job tree (M2d.3: the
//! tree does that) or only opens a tab of the bottom panel (the Program node links to its
//! G-code and Verify tabs): each runs commands or opens an editor, a window or a dialog.
//! What a button would need typed or chosen is in the inspector: a new job is for the
//! Preferences' default machine, else the library's first, changed on the job tree's Machine
//! node, and is named in the Job's inspector (M2f.3); a part is read in the units its file states (STL in mm) and
//! its units are changed in the part's inspector; a file is chosen in the file dialog (Open…,
//! Save as…, Import part…), dropped onto the window or opened from the recent files, never typed
//! (the UI tests answer a fake dialog, `harness::FakeDialog`). One action has one name, and one
//! button of the window is in the accent at a time, the next step of the job's state
//! ([`Shell::primary`], M2b.19: *New job* and *Import part…* here, the rest in the program
//! bar).
//!
//! The groups ([`groups`]; each name is a label of its own):
//!
//! * Job: New (New job; the machine it is for in its tooltip), File (Open… with the file dialog, Save,
//!   Save as…, Open recent), History (Undo, Redo), Setups (Add setup; a setup is removed by the
//!   bin on its row in the job tree, D62), Tools
//!   (Add tool, Tool library…: the window of [`crate::tool_library`], M2d.8), Send (Send to
//!   machine: the verified program opened in the user's G-code sender, enabled exactly when
//!   the program bar's Export is, [`crate::send`], D148), Preferences (Preferences…, the dialog
//!   of [`crate::prefs`]);
//! * Geometry: Import (Import part… with the file dialog; the formats it reads in its
//!   tooltip), Arrange (Align, which opens the selected part's inspector at *Align with
//!   stock*, [`crate::align`]; Lay flat, Move / turn, then Turn 90° about X, Y and Z, Mirror in
//!   X and Y: the part selected in the job tree or the 3D view, each one `part.transform`,
//!   [`crate::arrange`]), Nest (Nest parts…: the nesting editor of the active setup in the
//!   inspector, whose *Nest* runs `job.nest`, [`crate::nest`]).
//!   A part's position and rotation are typed in its inspector, which holds its pose only;
//! * Toolpaths: Add 2D, Add 3D and Add laser (one button per operation kind; a 3D kind greyed
//!   while the job has no 3D part, a laser kind while the machine or the job has no laser, the
//!   reason in its tooltip, M2l.16), and Operation (*Duplicate operation*, *Copy to setup…*:
//!   copies of the selected operation, [`crate::op_copy`]). The run order is
//!   the job tree's (M2c.7: an operation's row dragged, its bin, *Alt+Up*, *Alt+Down* and
//!   *Delete*), so the ribbon has no buttons for it.
//!
//! Verifying a program from elsewhere is a CLI command (`pathcraft-cli verify`).

use crate::RibbonTab;
use crate::Shell;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::theme::Tone;
use crate::workspace::Selection;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The operation kinds the Toolpaths tab adds, as the job format names them.
pub const OP_KINDS: [(&str, &str); 14] = [
    ("facing", "Add facing"),
    ("profile", "Add profile"),
    ("pocket", "Add pocket"),
    ("adaptive", "Add adaptive clearing"),
    ("chamfer", "Add chamfer"),
    ("drill", "Add drill"),
    ("thread", "Add thread milling"),
    ("engrave", "Add engraving"),
    ("vcarve", "Add V-carving"),
    ("zlevel", "Add Z-level roughing"),
    ("dropcutter", "Add raster finishing"),
    ("waterline", "Add waterline"),
    ("laser_line", "Add laser line"),
    ("laser_fill", "Add laser fill"),
];

/// The text an Add button shows under its icon, by its label: the kind alone, as its group's
/// name says what the button does ("Add 2D", "Add 3D", "Add laser"). Its label stays its
/// accessibility name and its tooltip's title (M2l.2: at 1280 points the full names did not fit
/// and the row showed icons alone). The Operation group's buttons are shortened the same way
/// ("Duplicate", "To setup…"; M2l.16), so that the tab still fits from 1100 points.
pub fn short_label(label: &str) -> Option<&'static str> {
    Some(match label {
        "Add facing" => "Facing",
        "Add profile" => "Profile",
        "Add pocket" => "Pocket",
        "Add adaptive clearing" => "Adaptive",
        "Add chamfer" => "Chamfer",
        "Add drill" => "Drill",
        "Add thread milling" => "Thread",
        "Add engraving" => "Engrave",
        "Add V-carving" => "V-carve",
        "Add Z-level roughing" => "Z-level",
        "Add raster finishing" => "Raster",
        "Add waterline" => "Waterline",
        "Add laser line" => "Line",
        "Add laser fill" => "Fill",
        crate::op_copy::DUPLICATE => "Duplicate",
        crate::op_copy::COPY_TO_SETUP => "To setup…",
        _ => return None,
    })
}

/// The operation kinds of the Add 3D group (M3.10); the others are in Add 2D.
pub const KINDS_3D: [&str; 3] = ["zlevel", "dropcutter", "waterline"];

/// The operation kinds of the Add laser group (M5.13): they burn with a laser.
pub const KINDS_LASER: [&str; 2] = ["laser_line", "laser_fill"];

/// Which Add group a kind's button is in.
fn add_group(kind: &str) -> &'static str {
    if KINDS_3D.contains(&kind) {
        "Add 3D"
    } else if KINDS_LASER.contains(&kind) {
        "Add laser"
    } else {
        "Add 2D"
    }
}

/// The ribbon's *Close job* (Ctrl+W): no job open afterwards, the start screen shows.
pub const CLOSE_JOB: &str = "Close job";

/// The start of *New job*'s note in its tooltip and description: "For generic-grbl-300x300"
/// (M2d.3; a line beside the button before).
pub const NEW_JOB_FOR: &str = "For ";

/// The entry point of a tab: its leftmost large button, the action a user starts it with (the
/// UI tests check that it is).
#[cfg(test)]
pub fn entry_point(tab: RibbonTab) -> &'static str {
    match tab {
        RibbonTab::Job => "New job",
        RibbonTab::Geometry => "Import part…",
        RibbonTab::Toolpaths => "Add facing",
    }
}

/// The names of a tab's groups, left to right: Add 3D and Add laser only while there are such
/// kinds.
pub fn groups(tab: RibbonTab) -> Vec<&'static str> {
    match tab {
        RibbonTab::Job => vec![
            "New",
            "File",
            "History",
            "Setups",
            "Tools",
            "Send",
            "Preferences",
        ],
        RibbonTab::Geometry => vec!["Import", "Arrange", "Nest"],
        RibbonTab::Toolpaths => {
            let mut g = vec!["Add 2D"];
            if OP_KINDS.iter().any(|(k, _)| KINDS_3D.contains(k)) {
                g.push("Add 3D");
            }
            if OP_KINDS.iter().any(|(k, _)| KINDS_LASER.contains(k)) {
                g.push("Add laser");
            }
            g.push("Operation");
            g
        }
    }
}

/// The icon of a ribbon or program bar button, by its label.
pub(crate) fn action_icon(label: &str) -> Option<Icon> {
    Some(match label {
        "New job" => Icon::NewJob,
        CLOSE_JOB => Icon::CloseJob,
        "Open…" => Icon::Open,
        "Save" => Icon::Save,
        "Save as…" => Icon::SaveAs,
        "Undo" => Icon::Undo,
        "Redo" => Icon::Redo,
        "Add setup" => Icon::AddSetup,
        "Add tool" => Icon::Tool,
        crate::tool_library::OPEN => Icon::Library,
        crate::prefs::PREFERENCES => Icon::Preferences,
        crate::send::SEND => Icon::Machine,
        "Import part…" => Icon::Import,
        crate::align::ALIGN => Icon::Stock,
        crate::arrange::TURN_X => Icon::TurnX,
        crate::arrange::TURN_Y => Icon::TurnY,
        crate::arrange::TURN_Z => Icon::TurnZ,
        crate::arrange::MIRROR_X => Icon::MirrorX,
        crate::arrange::MIRROR_Y => Icon::MirrorY,
        crate::arrange::LAY_FLAT => Icon::LayFlat,
        crate::move_turn::MOVE_TURN => Icon::MoveTurn,
        crate::nest::NEST => Icon::Nest,
        "Add facing" => Icon::Facing,
        "Add profile" => Icon::Profile,
        "Add pocket" => Icon::Pocket,
        "Add adaptive clearing" => Icon::Adaptive,
        "Add chamfer" => Icon::Chamfer,
        "Add drill" => Icon::Drill,
        "Add thread milling" => Icon::Thread,
        "Add engraving" => Icon::Engrave,
        "Add V-carving" => Icon::Vcarve,
        "Add Z-level roughing" => Icon::ZLevel,
        "Add raster finishing" => Icon::Raster,
        "Add waterline" => Icon::Waterline,
        "Add laser line" => Icon::LaserLine,
        "Add laser fill" => Icon::LaserFill,
        crate::op_copy::DUPLICATE | crate::op_copy::COPY_TO_SETUP => Icon::Copy,
        "Calculate setup" | "Calculate all" => Icon::Calculate,
        "Export G-code…" => Icon::Export,
        crate::view3d::SIMULATE => Icon::Simulate,
        _ => return None,
    })
}

/// What a ribbon or program bar button does, in plain words, for its tooltip (the start
/// screen's buttons too).
pub fn what(label: &str) -> Option<&'static str> {
    if let Some(w) = crate::arrange::what(label)
        .or_else(|| crate::nest::what(label))
        .or_else(|| (label == crate::align::ALIGN).then_some(crate::align::ALIGN_WHAT))
    {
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
        CLOSE_JOB => {
            "Closes the job and goes back to the start screen; asks first when it has unsaved \
             edits"
        }
        "Undo" => "Takes back the last edit of the job",
        "Redo" => "Makes the last edit taken back again",
        // What a setup is (owner review 2, point 2): a job of one shows none (M2c.10).
        "Add setup" => {
            "Opens the editor of a new setup in the inspector: another clamping of the stock \
             (the part turned over, another fixture) with its own stock, origin and operations. \
             A job of one setup shows these under the job, a job of two or more under each setup"
        }
        "Add tool" => "Opens the editor of a new tool of the job in the inspector",
        crate::tool_library::OPEN => {
            "Opens your tool library: its tools, Add to job, their T numbers, and the library's \
             import and export"
        }
        crate::send::SEND => {
            "Writes the verified program, as Export writes it, to a file in PathCraft's cache \
             folder and starts your G-code sender with it (its command line is in the \
             preferences, under Machines); PathCraft itself sends nothing to the machine"
        }
        crate::prefs::PREFERENCES => {
            "Opens the preferences: when tooltips show, the machine and material of a new job, \
             and the folders the file dialogs start in"
        }
        "Import part…" => {
            "Reads a part file chosen in the file dialog (STL, 3MF, STEP, DXF or SVG), in the \
             units the file states (STL in mm), and adds it to the job; a part's units are \
             changed in its inspector, and Align puts it on the stock"
        }
        "Add facing" => "Opens the editor of a new facing operation: flattens the stock's top",
        crate::op_copy::DUPLICATE => {
            "Adds a copy of the selected operation right after it, and selects it"
        }
        crate::op_copy::COPY_TO_SETUP => {
            "Asks which other setup gets a copy of the selected operation, at the end of its \
             run order"
        }
        "Add profile" => {
            "Opens the editor of a new profile operation: cuts along a contour of the drawing"
        }
        "Add pocket" => {
            "Opens the editor of a new pocket operation: clears the area inside a contour"
        }
        "Add adaptive clearing" => {
            "Opens the editor of a new adaptive clearing: clears the area inside a contour, \
             keeping the tool's engagement within a target"
        }
        "Add chamfer" => {
            "Opens the editor of a new chamfer: bevels the edges along a contour with a chamfer \
             mill or a V-bit"
        }
        "Add drill" => "Opens the editor of a new drill operation: drills the drawing's holes",
        "Add thread milling" => {
            "Opens the editor of a new thread milling operation: threads the drawing's holes or \
             bosses with a thread mill"
        }
        "Add engraving" => {
            "Opens the editor of a new engraving: follows the drawing's curves with the tool's \
             tip, with a V-bit, an engraver or an end mill"
        }
        "Add V-carving" => {
            "Opens the editor of a new V-carving: a V-bit cuts the drawing's regions with sloped \
             walls and sharp corners, optionally down to a flat floor"
        }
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
        "Add laser line" => {
            "Opens the editor of a new laser line: a laser burns a drawing's curves, once to \
             engrave or in passes to cut"
        }
        "Add laser fill" => {
            "Opens the editor of a new laser fill: a laser fills a drawing's closed regions with \
             raster lines"
        }
        "Calculate setup" => {
            "Makes the selected setup's toolpaths and G-code and checks them in the verifier"
        }
        "Calculate all" => {
            "Makes the job's toolpaths and G-code, every program of it, and checks them in the \
             verifier"
        }
        crate::view3d::SIMULATE => crate::view3d::SIMULATE_ABOUT,
        "Export G-code…" => {
            "Writes the G-code of the program the bar shows to a file chosen in the file \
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

/// Where the ribbon keeps the accent button of this frame's state ([`Shell::primary`]).
fn primary_id() -> egui::Id {
    egui::Id::unique("pathcraft_ribbon_primary")
}

/// Where the ribbon notes the buttons it drew in the accent this frame.
fn drawn_primary_id() -> egui::Id {
    egui::Id::unique("pathcraft_ribbon_drawn_primary")
}

/// The buttons the ribbon and the program bar drew in the accent in the last frame, by label:
/// at most one (M2b.19; the UI tests check it).
#[cfg(test)]
pub fn drawn_primaries(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp(drawn_primary_id()))
        .unwrap_or_default()
}

/// The tone of the ribbon button `label` this frame: the accent for the state's next step
/// ([`Shell::primary`]).
fn tone(ui: &Ui, label: &str) -> Tone {
    let primary: Option<&'static str> = ui.data(|d| d.get_temp(primary_id())).flatten();
    if primary == Some(label) {
        Tone::Primary
    } else {
        Tone::Normal
    }
}

/// The button of a ribbon or program bar action, with its icon.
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
    /// A button of the program bar: the icon before the text, one row high, whatever the
    /// ribbon shows.
    Bar,
    /// A button of a program bar too narrow for the names: the icon alone, the name in its
    /// tooltip and accessibility label.
    BarIcon,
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
pub(crate) fn ribbon_button_note(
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
        Some(icon)
            if size == Size::BarIcon || (size != Size::Bar && theme::ribbon_compact(ui.ctx())) =>
        {
            ActionButton::icon_only(icon, label)
        }
        _ => match (short_label(label), action_icon(label)) {
            (Some(short), Some(icon)) => ActionButton::new(short).icon(icon).named(label),
            _ => action_button(label),
        },
    }
    .tone(tone);
    let b = match size {
        Size::Large => b.large().min_height(theme::size::RIBBON),
        Size::Small => b.small(),
        Size::Bar | Size::BarIcon => b,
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
    /// tabs, and the selected tab's groups in one row that never wraps. Below
    /// 1100 px the buttons show icons alone; a row still too wide for the window scrolls
    /// sideways rather than growing.
    pub(crate) fn ribbon_ui(&mut self, ui: &mut Ui) {
        // The one button in the accent this frame (M2b.19), and none drawn so far (the frame
        // may draw the ribbon twice, the second time with icons alone).
        let primary = self.primary();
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
            // Beside it (M2i.1): back to the start screen, after the prompt for unsaved edits.
            theme::ribbon_stack(ui, |ui| {
                if ribbon_button(ui, CLOSE_JOB, Size::Small, has_job) {
                    self.close_job();
                }
            });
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
        // D148 (M2k.1): the verified program opened in the user's own G-code sender, enabled
        // exactly when Export is ([`crate::send`]).
        theme::ribbon_group(ui, "Send", |ui| {
            let ready = self.send_ready();
            if ribbon_button(
                ui,
                crate::send::SEND,
                Size::Large,
                ready.as_ref().map(|_| ()).map_err(String::as_str),
            ) {
                self.send_to_machine();
            }
        });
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
        self.job_replaced(true);
        true
    }

    /// What follows a job opened or started (`open`), or closed: the workspace of the old job
    /// (its calculations, hidden items, last result, selection and editors) goes, and the shell
    /// reads the session's job again, or shows none.
    pub(crate) fn job_replaced(&mut self, open: bool) {
        self.msgs.new_job();
        self.ws.calcs.clear();
        self.ws.fit_pending.clear();
        self.ws.hidden_ops.clear();
        self.ws.hidden_parts.clear();
        self.ws.hidden_rows.clear();
        self.sync_hidden();
        self.ws.last_result = None;
        self.ws.selection = Selection::None;

        self.ws.forms.clear();
        if open {
            self.refresh();
            // The job's tools from a library take what their library has now (M2i.7).
            self.refresh_from_libraries();
        } else {
            self.refresh_from(None);
        }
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
        // The selected part aligned with the stock in its inspector (M2h.9, `crate::align`),
        // turned, mirrored or laid flat (M2e.6, `crate::arrange`).
        theme::ribbon_group(ui, "Arrange", |ui| {
            use crate::arrange::*;
            let mut clicked = None;
            // Each button with why it cannot run, if it cannot.
            let mut button = |ui: &mut Ui, label: &'static str, why: Option<String>, size| {
                if ribbon_button(ui, label, size, why.as_deref().map_or(Ok(()), Err)) {
                    clicked = Some(label);
                }
            };
            // *Align* opens the part's inspector at *Align with stock* (M2h.9).
            button(
                ui,
                crate::align::ALIGN,
                self.align_why_not().err(),
                Size::Large,
            );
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
        // Copies of the parts packed onto the active setup's stock (M5.20, `crate::nest`).
        theme::ribbon_group(ui, "Nest", |ui| {
            let why = self.nest_why_not().err();
            if ribbon_button(
                ui,
                crate::nest::NEST,
                Size::Large,
                why.as_deref().map_or(Ok(()), Err),
            ) {
                self.open_nest();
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
        // A job of one part (M2m.1): its operations that name no part work on that part, which
        // stops being "the only part" now; they name it in the same edit, one undo step.
        let (mut patch, named) = match taken.as_slice() {
            [only] => self
                .ws
                .job
                .as_ref()
                .map_or_else(Default::default, |j| name_the_only_part(&j.job, only)),
            _ => Default::default(),
        };
        patch.insert(0, json!({ "op": "add", "path": "/parts/-", "value": part }));
        let added = self
            .edit("job.edit", json!({ "patch": patch, "summary": summary }))
            .is_some();
        if added {
            if let ([only], false) = (taken.as_slice(), named.is_empty()) {
                self.msgs.push(
                    Severity::Info,
                    crate::messages::code::OPS_NAME_PART,
                    match named.as_slice() {
                        [one] => format!(
                            "Operation {one} now names part {only}, which it worked on as the \
                             job's only part"
                        ),
                        many => format!(
                            "Operations {} now name part {only}, which they worked on as the \
                             job's only part",
                            many.join(", ")
                        ),
                    },
                    None,
                    None,
                );
            }
            self.ws.selection = Selection::Part(id);
        }
        added
    }

    /// Why the job or its machine cannot use an operation of `kind` (M2l.16): a 3D operation
    /// needs a 3D part (STL, 3MF or STEP), a laser operation a machine with a laser and a
    /// laser in the job. `None`: it can, or there is no job to say.
    pub(crate) fn kind_unusable(&self, kind: &str) -> Option<String> {
        let job = &self.ws.job.as_ref()?.job;
        if KINDS_3D.contains(&kind) {
            let solid = job["parts"].as_array().is_some_and(|parts| {
                parts
                    .iter()
                    .any(|p| matches!(p["source"]["format"].as_str(), Some("stl" | "3mf" | "step")))
            });
            if !solid {
                return Some(
                    "The job has no 3D part: import an STL, 3MF or STEP part first".to_owned(),
                );
            }
        }
        if KINDS_LASER.contains(&kind) {
            let machine = &job["machine"];
            let laser = match machine["inline"].as_object() {
                Some(m) => Some(m.get("laser").is_some_and(serde_json::Value::is_object)),
                None => machine["ref"]["id"].as_str().and_then(|id| {
                    self.ws.machines.iter().find(|m| m["id"] == id).map(|m| {
                        m["heads"]
                            .as_array()
                            .is_some_and(|h| h.iter().any(|k| k == "laser"))
                    })
                }),
            };
            if laser == Some(false) {
                return Some(
                    "The machine has no laser: choose a machine with one on the job tree's \
                     Machine node"
                        .to_owned(),
                );
            }
            if job["lasers"].as_array().is_none_or(Vec::is_empty) {
                return Some(
                    "The job has no laser: add it to the job file's `lasers` (its spot \
                     diameter and focus distance)"
                        .to_owned(),
                );
            }
        }
        None
    }

    fn toolpaths_tab(&mut self, ui: &mut Ui) {
        let setup = match (&self.ws.job, self.setup_index()) {
            (None, _) => Err("Open a job first"),
            (_, None) => Err("Choose the stock and origin first"),
            _ => Ok(()),
        };
        let add = |ui: &mut Ui, shell: &mut Shell, group: &str| {
            for (kind, label) in OP_KINDS {
                if add_group(kind) != group {
                    continue;
                }
                let why = shell.kind_unusable(kind);
                let enabled = setup.and(why.as_deref().map_or(Ok(()), Err));
                if ribbon_button(ui, label, Size::Large, enabled) {
                    shell.ws.forms.remove("new-op");
                    shell.select(Selection::NewOp(kind.to_owned()));
                }
            }
        };
        theme::ribbon_group(ui, "Add 2D", |ui| add(ui, self, "Add 2D"));
        for group in ["Add 3D", "Add laser"] {
            if groups(RibbonTab::Toolpaths).contains(&group) {
                theme::ribbon_group(ui, group, |ui| add(ui, self, group));
            }
        }
        // Copies of the selected operation (M2l.16, `crate::op_copy`).
        theme::ribbon_group(ui, "Operation", |ui| {
            ui.vertical(|ui| self.operation_group(ui));
        });
    }
}

/// The patch that names part `only` in every operation of `job` that names no part (M2m.1),
/// and those operations' ids: what worked on the job's only part keeps working on it once a
/// second part joins. Operations that read no part are left alone: engraved text
/// (`geometry.text`) and a pocket that clears a V-carving (`pocket.clears`), which takes the
/// carving's part.
pub(crate) fn name_the_only_part(job: &Value, only: &str) -> (Vec<Value>, Vec<String>) {
    let mut patch = Vec::new();
    let mut named = Vec::new();
    let setups = job["setups"].as_array().map_or(&[][..], Vec::as_slice);
    for (s, setup) in setups.iter().enumerate() {
        let ops = setup["operations"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for (o, op) in ops.iter().enumerate() {
            let geometry = &op["geometry"];
            let clears = op["kind"]["pocket"].get("clears").is_some();
            if geometry.get("part").is_some() || geometry.get("text").is_some() || clears {
                continue;
            }
            let at = format!("/setups/{s}/operations/{o}/geometry");
            patch.push(if geometry.is_object() {
                json!({ "op": "add", "path": format!("{at}/part"), "value": only })
            } else {
                json!({ "op": "add", "path": at, "value": { "part": only } })
            });
            named.push(op["id"].as_str().unwrap_or_default().to_owned());
        }
    }
    (patch, named)
}
