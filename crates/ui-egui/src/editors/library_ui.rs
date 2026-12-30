//! The user's library in the shell: its window (M2i.5), opened from the Job tab's *Tool
//! library…* and the new tool editor's *From your tool library…*, and, in a job tool's
//! inspector, how that tool stands to the library.
//!
//! The window is **not modal**: it floats over the shell, moves and resizes, and the job stays
//! usable behind it; its own close button and *Close tool library* close it. The prompts it
//! opens (an import's clashes, *Delete*) are modal over it.
//!
//! * Top: *Add library tool* (which offers the cutter kinds), *Duplicate*, *Delete*, *Add to
//!   job* for the tool shown, *Import library…* and *Export library…*, and what the library
//!   is (where it came from, whether it can be kept, its demo tools).
//! * Left: the tree of `tool_library::window::tree`: the libraries, each one's cutter kinds
//!   and the user's folders under a kind, with their counts. A row shows its tools in the
//!   list.
//! * Middle: the search field over the list of the node's tools, sorted by the heading
//!   clicked (a second click reverses it); a row ("Library tool flat6.35") shows its tool at
//!   the right and carries a mark while the tool has edits that are not applied.
//! * Right: the tool shown. Its drawing (`tool_drawing`), every value of it as a field of its
//!   form, and under them the feeds and speeds per material as a table, one row a preset;
//!   *Apply library tool* and *Reset library tool* (`tool_library::edit`).
//!
//! A job tool's inspector says how it stands to the libraries ([`crate::tool_library::Link`]):
//! a tool from a library offers *Detach from library* (one `job.edit`, undoable), one that is
//! not in a library *Save to library*, which links it; both offer *Save as preset for
//! <material>*. What the buttons do is `library_link.rs`'.

use super::material_text;
use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::form::Kind;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use crate::tool_library;
use crate::tool_library::DEMO_NOTE;
use crate::tool_library::Link;
use crate::tool_library::Origin;
use crate::tool_library::edit;
use crate::tool_library::edit::NEW_TOOL;
use crate::tool_library::edit::WindowState;
use crate::tool_library::is_demo;
use crate::tool_library::window;
use crate::tool_library::window::Column;
use crate::tool_library::window::TreeRow;
use egui::Ui;
use serde_json::Value;

/// The height of a row of the window's tree and list, in points.
const ROW: f32 = 22.0;

/// What a click in the window asks for; done once the window is drawn.
enum Ask {
    Close,
    Node(window::Node),
    Sort(Column),
    Show(String),
    Adding,
    New(&'static str),
    Duplicate,
    Delete,
    AddToJob,
    Apply,
    Reset,
}

impl Shell {
    /// The tool library window, while it is open: a window over the shell, not modal.
    pub(crate) fn library_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.library.window.clone() else {
            return;
        };
        // A library gone meanwhile: the first one.
        if !self
            .libraries()
            .iter()
            .any(|l| l.name == state.node.library)
        {
            let first = self.libraries().first().map(|l| l.name.clone());
            state.node = window::Node::library(first.as_deref().unwrap_or_default());
        }
        let library = state.node.library.clone();
        // A tool gone meanwhile (deleted, or renamed by an import) is shown no more.
        state.shown = state
            .shown
            .filter(|id| self.library_source(&library, id).is_some());
        // The tree and the list's order, worked out when something changed, not every frame.
        let listing = self.library_listing(&state).clone();
        let mut asks: Vec<Ask> = Vec::new();
        let mut open = true;
        let screen = ctx.content_rect();
        let size = egui::vec2(
            (screen.width() - 80.0).clamp(480.0, 1040.0),
            (screen.height() - 120.0).clamp(320.0, 680.0),
        );
        egui::Window::new("Tool library")
            .id(egui::Id::unique("tool_library_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(size)
            .min_size([440.0, 280.0])
            .default_pos(screen.center() - size / 2.0)
            .frame(tool_library::prompt_frame())
            .show(ctx, |ui| {
                self.library_toolbar(ui, &state, &mut asks);
                ui.separator();
                egui::Panel::left("tool_library_tree")
                    .resizable(true)
                    .default_size(190.0)
                    .size_range(120.0..=320.0)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("tool_library_tree_rows")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for row in &listing.tree {
                                    let on = row.node == state.node;
                                    if tree_row(ui, row, on).clicked() && !on {
                                        asks.push(Ask::Node(row.node.clone()));
                                    }
                                }
                            });
                    });
                egui::Panel::left("tool_library_list")
                    .resizable(true)
                    .default_size(280.0)
                    .size_range(180.0..=460.0)
                    .show(ui, |ui| {
                        self.library_list(ui, &listing.order, &mut state, &mut asks)
                    });
                egui::ScrollArea::vertical()
                    .id_salt("tool_library_tool")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match state.shown.clone() {
                        Some(id) => self.library_tool_ui(ui, &library, &id, &mut asks),
                        None => {
                            theme::hint(ui, "Select a tool in the list to see and edit it here.");
                        }
                    });
            });
        if !open {
            asks.push(Ask::Close);
        }
        // The search text typed this frame stays; the rest is what the clicks ask for.
        if self.library.window.is_some() {
            self.library.window = Some(state.clone());
        }
        for ask in asks {
            self.library_ask(&library, state.shown.as_deref(), ask);
        }
    }

    /// Does what a click in the window asked for.
    fn library_ask(&mut self, library: &str, shown: Option<&str>, ask: Ask) {
        self.repaint = true;
        match (ask, shown) {
            (Ask::Close, _) => self.close_library_window(),
            (Ask::Node(node), _) => {
                if let Some(w) = self.library.window.as_mut() {
                    w.node = node;
                }
            }
            (Ask::Sort(column), _) => {
                if let Some(w) = self.library.window.as_mut() {
                    w.sort = w.sort.clicked(column);
                }
            }
            (Ask::Show(id), _) => self.show_library_tool(&id),
            (Ask::Adding, _) => {
                if let Some(w) = self.library.window.as_mut() {
                    w.adding = !w.adding;
                }
            }
            (Ask::New(kind), _) => self.new_library_tool(kind),
            (Ask::Duplicate, Some(id)) => self.duplicate_library_tool(library, id),
            (Ask::Delete, Some(id)) => self.ask_delete_library_tool(library, id),
            (Ask::AddToJob, Some(id)) => self.add_library_tool(library, id),
            (Ask::Apply, Some(id)) => {
                self.apply_library_tool(library, id);
            }
            (Ask::Reset, Some(id)) => self.reset_library_tool(library, id),
            (Ask::Duplicate | Ask::Delete | Ask::AddToJob | Ask::Apply | Ask::Reset, None) => {}
        }
    }

    /// The window's top: the actions, then what the library is.
    fn library_toolbar(&mut self, ui: &mut Ui, state: &WindowState, asks: &mut Vec<Ask>) {
        let kept = self.library_kept();
        // A tool of the library, as it holds it: the new one is in none yet.
        let stored = state.shown.as_deref().filter(|id| *id != NEW_TOOL);
        let needs_tool = |kept: Result<(), &'static str>| match (stored, kept) {
            (None, _) => Err("Select a tool of the library in the list first"),
            (Some(_), Err(why)) => Err(why),
            (Some(_), Ok(())) => Ok(()),
        };
        let button = |ui: &mut Ui, b: ActionButton<'_>, ok: Result<(), &str>, tip: &str| {
            let r = ui.add_enabled(ok.is_ok(), b);
            match ok {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(tip),
            }
            .clicked()
        };
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                ActionButton::new(edit::ADD).icon(Icon::Add),
                kept,
                "Shows the kinds of tool to add; runs nothing",
            ) {
                asks.push(Ask::Adding);
            }
            if button(
                ui,
                ActionButton::new(edit::DUPLICATE).icon(Icon::Add),
                needs_tool(kept),
                "Stores a copy of the tool shown, as the library holds it, under a free name \
                 (tools.check) and shows it",
            ) {
                asks.push(Ask::Duplicate);
            }
            if button(
                ui,
                ActionButton::new(edit::DELETE).icon(Icon::Remove),
                needs_tool(kept),
                "Deletes the tool shown from the library; asks first, since Undo does not \
                 bring it back",
            ) {
                asks.push(Ask::Delete);
            }
            let job = match (&self.ws.job, stored) {
                (_, None) => Err("Select a tool of the library in the list first"),
                (None, _) => Err("No job open: open or start one first"),
                (Some(_), Some(_)) => Ok(()),
            };
            if button(
                ui,
                ActionButton::new("Add to job").icon(Icon::Add).primary(),
                job,
                "Copies the tool, as the library holds it, into the job's tools, so the job \
                 stays complete on its own: a free id where the job uses its own; its T number \
                 where no job tool has it, else the next free one. The window stays open.",
            ) {
                asks.push(Ask::AddToJob);
            }
            self.library_file_buttons(ui);
            if theme::button(ui, tool_library::CLOSE)
                .on_hover_text(
                    "Closes the window; edits that are not applied stay with their tools",
                )
                .clicked()
            {
                asks.push(Ask::Close);
            }
        });
        if state.adding {
            ui.horizontal_wrapped(|ui| {
                theme::hint(ui, "A new");
                // Never over a new tool that holds typed values.
                let blocked = self.library_new_blocked();
                for (kind, _) in window::KINDS {
                    let label = edit::new_kind_label(kind);
                    let r = ui.add_enabled(blocked.is_none(), ActionButton::new(&label));
                    let r = match blocked {
                        Some(why) => r.on_disabled_hover_text(why),
                        None => r.on_hover_text(
                            "Starts a new tool of this kind here; it is in the library once \
                             you apply it",
                        ),
                    };
                    if r.clicked() {
                        asks.push(Ask::New(kind));
                    }
                }
            });
        }
        self.library_overview(ui);
    }

    /// The library as a whole: where it came from, whether it can be kept, and its demo
    /// tools.
    fn library_overview(&mut self, ui: &mut Ui) {
        let lib = self.tool_library().clone();
        ui.horizontal_wrapped(|ui| {
            // Where the library came from is a state; what it is for is in the tooltip (M2d.3).
            match self.library_origin() {
                Origin::Demo => theme::hint(ui, "The demo tools of a fresh installation")
                    .on_hover_text("Save your own tools here from a job, or add them."),
                Origin::Stored => theme::hint(ui, "Your tools, kept from job to job"),
                Origin::Unreadable => theme::status(
                    ui,
                    theme::Severity::Warning,
                    "The stored library could not be read (Messages tab): it starts empty",
                ),
                Origin::NotLoaded => theme::hint(ui, "Not loaded."),
            };
            if let Err(why) = self.library_kept() {
                theme::status(ui, theme::Severity::Warning, why);
            }
            if !lib.lasers.is_empty() {
                theme::hint(
                    ui,
                    format!(
                        "{} laser head{} kept in the library",
                        lib.lasers.len(),
                        if lib.lasers.len() == 1 { "" } else { "s" }
                    ),
                )
                .on_hover_text(
                    "Laser heads are read from the library file and kept in it. They cannot \
                     be edited here or added to a job yet.",
                );
            }
            if lib.tools.iter().any(is_demo) {
                theme::status(
                    ui,
                    theme::Severity::Warning,
                    format!("Demo tools: {DEMO_NOTE}"),
                );
            }
        });
    }

    /// *Import library…* and *Export library…* (M2d.7), each saying why when it is disabled.
    fn library_file_buttons(&mut self, ui: &mut Ui) {
        let dialog = self.dialog_ready();
        let import_ok = self.library_kept().and(dialog);
        let r = ui.add_enabled(
            import_ok.is_ok(),
            ActionButton::new(tool_library::IMPORT).icon(Icon::Open),
        );
        let r = match import_ok {
            Err(why) => r.on_disabled_hover_text(why),
            Ok(()) => r.on_hover_text(
                "Adds the tools of a library file (pathcraft.tools/1) to yours; asks once what \
                 to do where its tools have your ids with other values",
            ),
        };
        if r.clicked() {
            self.import_library_dialog();
        }
        let r = ui.add_enabled(
            dialog.is_ok(),
            ActionButton::new(tool_library::EXPORT).icon(Icon::Save),
        );
        let r = match dialog {
            Err(why) => r.on_disabled_hover_text(why),
            Ok(()) => r.on_hover_text(
                "Writes your tool library to a file (pathcraft.tools/1) another installation \
                 imports",
            ),
        };
        if r.clicked() {
            self.export_library_dialog();
        }
    }

    /// The window's middle: the search field, the headings that sort, and the tools of the
    /// node selected.
    fn library_list(
        &mut self,
        ui: &mut Ui,
        order: &[usize],
        state: &mut WindowState,
        asks: &mut Vec<Ask>,
    ) {
        let before = state.search.clone();
        theme::text_field(ui, edit::SEARCH, &mut state.search, "Search").on_hover_text(
            "Every word typed must be in a tool's name, description, kind, folder or notes",
        );
        // The list follows the search with the next frame.
        self.repaint |= state.search != before;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            for column in Column::ALL {
                if sort_button(ui, column, state.sort).clicked() {
                    asks.push(Ask::Sort(column));
                }
            }
        });
        let library = state.node.library.clone();
        // The new tool heads the list while the node and the search hold it, until it is
        // applied.
        let draft = self
            .library_source(&library, NEW_TOOL)
            .filter(|d| state.node.holds(&library, d) && window::matches(d, &state.search));
        let lead = usize::from(draft.is_some());
        let total = order.len().saturating_add(lead);
        if total == 0 {
            theme::hint(
                ui,
                if state.search.trim().is_empty() {
                    "No tools here yet."
                } else {
                    "No tool here matches the search."
                },
            );
        }
        let tools = self
            .libraries()
            .iter()
            .find(|l| l.name == library)
            .map_or(&[][..], |l| l.tools.as_slice());
        let units = self.units();
        ui.spacing_mut().item_spacing.y = 1.0;
        // Only the rows in view are laid out: a library may hold a thousand tools.
        egui::ScrollArea::vertical()
            .id_salt("tool_library_list_rows")
            .auto_shrink([false, false])
            .show_rows(ui, ROW, total, |ui, rows| {
                for row in rows {
                    let tool = match row.checked_sub(lead) {
                        None => draft,
                        Some(at) => order.get(at).and_then(|i| tools.get(*i)),
                    };
                    let Some(t) = tool else { continue };
                    let id = t["id"].as_str().unwrap_or(NEW_TOOL);
                    let on = state.shown.as_deref() == Some(id);
                    let edited = self.library_edited(&library, id);
                    if tool_row(ui, t, on, edited, units).clicked() && !on {
                        asks.push(Ask::Show(id.to_owned()));
                    }
                }
            });
    }

    /// The tool shown: its title, whether the job holds it, its buttons, its drawing, its
    /// form, and the table of its feeds.
    fn library_tool_ui(&mut self, ui: &mut Ui, library: &str, id: &str, asks: &mut Vec<Ask>) {
        let Some(t) = self.library_source(library, id).cloned() else {
            return;
        };
        let new = id == NEW_TOOL;
        let kept = self.library_kept();
        let (fields, presets) = self.library_fields();
        let all = self.library_fields_all();
        let units = self.units();
        let busy = self.busy();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::S;
            let accent = theme::color::ACCENT_STROKE;
            theme::icon(ui, Icon::Tool, theme::size::ICON + 4.0, accent);
            let (title, label) = if new {
                let kind = window::kind_words(window::kind_of(&t)).to_lowercase();
                (
                    format!("New {kind}"),
                    format!("{}a new tool", tool_library::SHOWN),
                )
            } else {
                (id.to_owned(), format!("{}{id}", tool_library::SHOWN))
            };
            theme::title(ui, title)
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label.clone()));
        });
        if new {
            theme::hint(
                ui,
                format!("Not in the library {library} yet: Apply adds it."),
            );
        } else {
            self.in_job_line(ui, &t);
        }
        if is_demo(&t) {
            theme::status(
                ui,
                theme::Severity::Warning,
                format!("Demo tool: {DEMO_NOTE}"),
            );
        }
        let Some(form) = self.library_form(library, id) else {
            return;
        };
        let changed = form.changed();
        ui.horizontal_wrapped(|ui| {
            let ok = match (kept, changed || new) {
                (Err(why), _) => Err(why),
                (Ok(()), false) => Err("Nothing to apply: no value differs from the library's"),
                (Ok(()), true) => Ok(()),
            };
            let r = ui.add_enabled(
                ok.is_ok(),
                ActionButton::new(edit::APPLY).icon(Icon::Save).primary(),
            );
            let r = match ok {
                Err(why) => r.on_disabled_hover_text(why),
                Ok(()) => r.on_hover_text(
                    "Checks the library with these values (tools.check) and stores it; a \
                     problem is marked beside its field and nothing is stored",
                ),
            };
            if r.clicked() {
                asks.push(Ask::Apply);
            }
            let r = ui.add_enabled(
                changed || new,
                ActionButton::new(edit::RESET_EDIT).icon(Icon::Undo),
            );
            let r = if new {
                r.on_hover_text("Drops the new tool; runs nothing")
            } else {
                r.on_hover_text("Puts every value back to the library's; runs nothing")
                    .on_disabled_hover_text("No value differs from the library's")
            };
            if r.clicked() {
                asks.push(Ask::Reset);
            }
            if changed && !new {
                theme::status(ui, theme::Severity::Warning, "Edits not applied");
            }
        });
        ui.add_space(theme::space::XS);
        crate::tool_drawing::drawing_ui(ui, form, &all, units);
        let salt = format!("library:{library}:{id}");
        form.ui(ui, &salt, &fields);
        ui.add_space(theme::space::S);
        presets_table(ui, form, &presets, &salt);
        // A field left is checked once per change, unless this frame applies or resets; one
        // left while a long command runs is checked once that is done.
        let left = !busy && std::mem::take(&mut form.left) && form.values != form.checked;
        if left && asks.is_empty() {
            self.check_library_on_leave(library, id);
        }
        if let Some(notes) = t["notes"].as_str().filter(|s| !s.is_empty() && is_demo(&t)) {
            theme::hint(ui, notes);
        }
    }

    /// Whether the open job holds a copy of the library tool `t` (a tool linked to it), and
    /// how that copy stands to it.
    fn in_job_line(&self, ui: &mut Ui, t: &Value) {
        let Some(j) = &self.ws.job else {
            theme::hint(ui, "No job open: open or start one to add the tool to it.");
            return;
        };
        let id = t["id"].as_str().unwrap_or_default();
        // The library the window shows the tool of.
        let library = self
            .library
            .window
            .as_ref()
            .map_or_else(|| self.first_library_name(), |w| w.node.library.clone());
        match tool_library::job_copy(&j.job, &library, id) {
            None => {
                theme::hint(ui, "Not in this job.");
            }
            Some(e) => {
                let link = tool_library::link_status(&self.libraries, e);
                let number = crate::form::number_text(&e["tool"]["number"]);
                let copy = e["id"].as_str().unwrap_or_default();
                theme::icon_text(
                    ui,
                    link.icon(),
                    link.color(),
                    format!("In this job as T{number} {copy}: {}", link.text()),
                );
            }
        }
    }

    /// Over a job tool's editor (M2d.8, M2i.7): how it stands to the libraries, and what can
    /// be done about it, each button saying why when it is disabled: *Detach from library*
    /// for a tool from one, *Save to library* for one that is not in a library. A single
    /// preset is saved from an operation's feeds (M2d.9, `library_feeds`).
    pub(super) fn library_link_ui(&mut self, ui: &mut Ui, id: &str, tool: &Value) {
        let link = tool_library::link_status(&self.libraries, tool);
        ui.add_space(theme::space::XS);
        theme::icon_text(ui, link.icon(), link.color(), link.meaning(id));
        let kept = self.library_kept();
        ui.horizontal_wrapped(|ui| {
            if link != Link::NotInLibrary {
                let hover = format!(
                    "Makes this tool the job's alone: it is no longer refreshed from its \
                     library, and applying a change no longer changes the library tool; Undo \
                     takes it back\n{}",
                    crate::actions::tooltip(tool_library::DETACH).unwrap_or_default()
                );
                if ui
                    .add(ActionButton::new(tool_library::DETACH).icon(Icon::Unlinked))
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.detach_tool(id);
                }
            }
            // A tool of the job's own, or one its library lost, can be kept in a library.
            if matches!(link, Link::NotInLibrary | Link::ToolMissing { .. }) {
                let r = ui.add_enabled(
                    kept.is_ok(),
                    ActionButton::new("Save to library").icon(Icon::Save),
                );
                let r = match kept {
                    Err(why) => r.on_disabled_hover_text(why),
                    Ok(()) => r.on_hover_text(
                        "Keeps the tool for other jobs: the values as applied in the job, with \
                         all its presets, go to your tool library, and this tool is from the \
                         library from then on",
                    ),
                };
                if r.clicked() {
                    self.save_tool_to_library(id);
                }
            }
        });
    }
}

/// The words of a preset column's heading: its field's label without "Preset ", capitalised
/// ("Spindle (rpm)").
fn heading_of(label: &str) -> String {
    let rest = label.strip_prefix("Preset ").unwrap_or(label);
    let mut c = rest.chars();
    c.next()
        .map(|first| first.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The label of the cell of the field labelled `label` in the table's row `n` (from 1):
/// "Preset spindle (rpm), preset 2".
pub fn cell_label(label: &str, n: usize) -> String {
    format!("{label}, preset {n}")
}

/// The label of the button of row `n` (from 1) that shows its material's fields.
pub fn material_label(n: usize) -> String {
    format!("{MATERIAL_OF_PRESET}{n}")
}

/// How [`material_label`] starts.
pub const MATERIAL_OF_PRESET: &str = "Material of preset ";

/// The table's heading.
pub const FEEDS: &str = "Feeds and speeds per material";

/// The feeds and speeds per material of the tool in `form` as a table (M2i.5): one row a
/// preset of the form's list `presets`, its numbers edited in place (they are the form's
/// values, read and checked with the rest by *Apply*), its material shown in words on a
/// button that opens the material's own fields under the table. Rows are added and removed
/// here; what does not read is listed under the table by row.
fn presets_table(ui: &mut Ui, form: &mut Form, presets: &Field, salt: &str) {
    let localised = crate::units::localise(std::slice::from_ref(presets), form.units);
    let Some(Kind::List { fields, .. }) = localised.first().map(|f| &f.kind) else {
        return;
    };
    let key = presets.ptr.as_str();
    let (numbers, others): (Vec<&Field>, Vec<&Field>) = fields
        .iter()
        .partition(|f| matches!(f.kind, Kind::Num { .. }));
    theme::group(ui, FEEDS, |ui| {
        let n = form.count(key);
        if n == 0 {
            theme::hint(ui, "None: the feeds are typed in each operation.");
        }
        // The materials in words, from the values as they stand.
        let built = form.clone().build_all(std::slice::from_ref(presets));
        let open_id = egui::Id::unique((salt, "preset-material"));
        let mut open: Option<usize> = ui.data(|d| d.get_temp(open_id));
        let mut remove = None;
        let cell = (ui.available_width() / 8.0).clamp(40.0, 92.0);
        // Rows of cells of fixed widths (no grid, which settles over several frames, and no
        // scroll area of its own): the cells narrow with the window, and the tool's own scroll
        // area brings a cell into view.
        let gap = ui.spacing().item_spacing.x;
        let columns = numbers.len() as f32;
        let first = (ui.available_width() - columns * (cell + gap) - 30.0).clamp(64.0, 220.0);
        let height = ui.spacing().interact_size.y;
        if n > 0 {
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(first, height), |ui| theme::hint(ui, "Material"));
                for f in &numbers {
                    ui.allocate_ui(egui::vec2(cell, height), |ui| {
                        theme::hint(ui, heading_of(&f.label))
                            .on_hover_text(f.tooltip.clone().unwrap_or_default());
                    });
                }
            });
        }
        for i in 0..n {
            let item = format!("{key}/{i}");
            let material = material_text(&built[key.trim_start_matches('/')][i]["material"]);
            let demo = is_demo(&form.source[key.trim_start_matches('/')][i]);
            let text = if demo {
                format!("{material} (demo values)")
            } else {
                material
            };
            let name = format!("{}: {text}", material_label(i + 1));
            ui.horizontal(|ui| {
                let r = ui
                    .add_sized([first, height], ActionButton::new(&text).named(&name))
                    .on_hover_text(format!(
                        "{text}: shows the material's fields under the table"
                    ));
                if r.clicked() {
                    open = if open == Some(i) { None } else { Some(i) };
                }
                for f in &numbers {
                    let k = format!("{item}{}", f.ptr);
                    let mut s = form.values.get(&k).cloned().unwrap_or_default();
                    let label = cell_label(&f.label, i + 1);
                    let r = theme::text_edit(ui, &mut s, &label, "required", cell);
                    if let Some(e) = form.errors.get(&k) {
                        r.on_hover_text(e.as_str());
                    }
                    form.values.insert(k, s);
                }
                if theme::icon_button(ui, Icon::Remove, &format!("Remove preset {}", i + 1))
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        // What does not read, by row: a cell has no room for it.
        for i in 0..n {
            for f in &numbers {
                let k = format!("{key}/{i}{}", f.ptr);
                if let Some(e) = form.errors.get(&k) {
                    let what = theme::split_unit(&f.label).0;
                    ui.colored_label(
                        theme::color::ERROR,
                        format!("⚠ Preset {}, {what}: {e}", i + 1),
                    );
                }
            }
            if let Some(e) = form.errors.get(&format!("{key}/{i}#")) {
                ui.colored_label(theme::color::ERROR, format!("⚠ Preset {}: {e}", i + 1));
            }
        }
        if let Some(e) = form.errors.get(key) {
            ui.colored_label(theme::color::ERROR, format!("⚠ {e}"));
        }
        if let Some(i) = remove {
            form.remove_item(key, i);
            open = None;
        }
        if theme::icon_button(ui, Icon::Add, "Add preset").clicked() {
            form.add_item(key, fields);
            open = Some(n);
        }
        if let Some(i) = open.filter(|i| *i < form.count(key)) {
            theme::group(ui, &material_label(i + 1), |ui| {
                for f in &others {
                    form.field_at(ui, salt, f, &format!("{key}/{i}"));
                }
            });
        }
        ui.data_mut(|d| match open {
            Some(i) => {
                d.insert_temp(open_id, i);
            }
            None => d.remove::<usize>(open_id),
        });
    });
}

/// A row of the window's tree: the node's words and its count, indented by its depth;
/// selected while the list shows its tools. Its label is "Show <path> (<count>)".
fn tree_row(ui: &mut Ui, row: &TreeRow, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::click());
    let label = format!("{}{} ({})", edit::SHOW_NODE, row.path, row.count);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if selected {
            Some(theme::color::SELECTION)
        } else if response.hovered() {
            Some(theme::color::GROUP)
        } else {
            None
        };
        if let Some(f) = fill {
            painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), f);
        }
        let left = rect.left() + theme::space::S + f32::from(row.depth) * 14.0;
        let color = if row.depth == 0 {
            theme::color::HEADING
        } else {
            theme::color::TEXT
        };
        let font = egui::FontId::proportional(theme::size::BODY);
        let count = painter.text(
            egui::pos2(rect.right() - theme::space::S, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            row.count.to_string(),
            egui::FontId::proportional(theme::size::SMALL + 1.0),
            theme::color::HINT,
        );
        let mut job = egui::text::LayoutJob::simple_singleline(row.text.clone(), font, color);
        job.wrap.max_width = (count.left() - theme::space::S - left).max(1.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        painter.galley(
            egui::pos2(left, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
    response.on_hover_text(format!("{} ({})", row.path, row.count))
}

/// A heading of the list that sorts by `column`: "Sort by Name", selected while the list is
/// sorted by it, its value the direction.
fn sort_button(ui: &mut Ui, column: Column, sort: window::Sort) -> egui::Response {
    let on = sort.column == column;
    let label = format!("{}{}", edit::SORT_BY, column.text());
    let text = match (on, sort.descending) {
        (false, _) => column.text().to_owned(),
        (true, false) => format!("{} (up)", column.text()),
        (true, true) => format!("{} (down)", column.text()),
    };
    let button = ActionButton::new(&text).named(&label);
    let r = ui.add(if on { button.primary() } else { button });
    r.on_hover_text(if on {
        "Reverses the order"
    } else {
        "Sorts the list by this; a second click reverses the order"
    })
}

/// A row of the window's list: the tool's id and description, its diameter and T number at
/// the right, a demo tool marked, and a dot while it has edits that are not applied; selected
/// while it is shown. Its label is "Library tool <id>".
fn tool_row(
    ui: &mut Ui,
    t: &Value,
    selected: bool,
    edited: bool,
    units: crate::units::Units,
) -> egui::Response {
    let new = t["id"].as_str().is_none();
    let id = t["id"].as_str().unwrap_or("new tool");
    let mut name = t["tool"]["name"].as_str().unwrap_or_default().to_owned();
    // A demo tool says so, where its name does not.
    if is_demo(t) && !name.contains("demo") {
        name.push_str(" (demo)");
    }
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::click());
    let label = if new {
        format!("{}(new)", tool_library::TOOL_ROW)
    } else {
        format!("{}{id}", tool_library::TOOL_ROW)
    };
    let mut right = String::new();
    if let Some(d) = t["tool"]["cutter"]["d"].as_f64() {
        right.push_str(&format!("Ø {}", units.len(d)));
    }
    if let Some(n) = t["tool"]["number"].as_u64() {
        right.push_str(&format!("  T{n}"));
    }
    let mut shown = format!("{id}, {name}");
    if !right.is_empty() {
        shown.push_str(&format!(", {}", right.replace("  ", ", ")));
    }
    if edited {
        shown.push_str(", edits not applied");
    }
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label);
        info.current_text_value = Some(shown.clone());
        info
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if selected {
            Some(theme::color::SELECTION)
        } else if response.hovered() {
            Some(theme::color::GROUP)
        } else {
            None
        };
        if let Some(f) = fill {
            painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), f);
        }
        let icon = egui::Rect::from_center_size(
            egui::pos2(
                rect.left() + theme::space::XS + theme::size::ICON / 2.0,
                rect.center().y,
            ),
            egui::Vec2::splat(theme::size::ICON),
        );
        let color = if selected {
            theme::color::ACCENT_HIGHLIGHT
        } else {
            theme::color::LABEL
        };
        Icon::Tool.paint(painter, icon, color);
        if edited {
            // Drawn, not a glyph, so that the mark is not colour alone (M2d.5).
            painter.circle_filled(icon.right_top(), 3.0, theme::color::WARNING);
        }
        let small = egui::FontId::proportional(theme::size::SMALL + 1.0);
        let end = painter.text(
            egui::pos2(rect.right() - theme::space::XS, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            &right,
            small.clone(),
            theme::color::HINT,
        );
        let mut job = egui::text::LayoutJob::default();
        let body = egui::FontId::proportional(theme::size::BODY);
        job.append(id, 0.0, egui::TextFormat::simple(body, theme::color::TEXT));
        job.append(
            &name,
            theme::space::S,
            egui::TextFormat::simple(small, theme::color::HINT),
        );
        let left = icon.right() + theme::space::S;
        job.wrap.max_width = (end.left() - theme::space::S - left).max(1.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let pos = egui::pos2(left, rect.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, theme::color::TEXT);
    }
    response.on_hover_text(shown_tip(id, &name, &right))
}

fn shown_tip(id: &str, name: &str, right: &str) -> String {
    if right.is_empty() {
        format!("{id}: {name}")
    } else {
        format!("{id}: {name} ({})", right.replace("  ", ", "))
    }
}

/// Over a job tool's editor: which of its presets are demo values (M2b.25).
pub(super) fn demo_presets_note(ui: &mut Ui, tool: &Value) {
    let demo: Vec<String> = tool["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| is_demo(p))
        .map(|p| material_text(&p["material"]))
        .collect();
    if !demo.is_empty() {
        theme::status(
            ui,
            theme::Severity::Warning,
            format!(
                "Presets for {} are {DEMO_NOTE}. A preset whose numbers you change and apply \
                 is yours.",
                demo.join(", "),
            ),
        );
    }
}
