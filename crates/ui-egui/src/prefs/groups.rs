//! The Preferences in groups with a search (M2i.9): the groups on the left, the chosen group's
//! rows on the right, a search over every row above them.
//!
//! Every row of the dialog is an entry of [`ROWS`]: its group, its accessibility label and the
//! words it is found by. The search shows the groups with a row that matches, and in them only
//! the rows that match (all of a group whose title matches); every word typed must be found in
//! the row's group title, label or words, whatever the case. The same table is what the tests
//! hold the dialog to: each row drawn is in it, and each of its rows is drawn.
//!
//! The *Tool libraries* group (D119): the libraries in the user's order (*Move up*, *Move
//! down*; the order is the Preferences' `tool_libraries.order`, how the app lists them and
//! nothing more), each with whether a new job uses it (`new_job.libraries`: a new job's
//! `libraries`, names only), *Add library*, *Remove* (after a confirmation, the file set aside,
//! `Shell::remove_library`) and the folder with *Open tool libraries folder*. Adding and
//! removing act at once, as the library window's actions do; the order and the defaults apply
//! with *Apply preferences*.

use super::Draft;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use egui::Ui;

/// The groups, in the order the dialog lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    General,
    Appearance,
    Units,
    NewJobs,
    ToolLibraries,
    Machines,
    Files,
    About,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::General,
        Group::Appearance,
        Group::Units,
        Group::NewJobs,
        Group::ToolLibraries,
        Group::Machines,
        Group::Files,
        Group::About,
    ];

    /// Its title: the list's entry and the right side's heading.
    pub fn title(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::Appearance => "Appearance",
            Group::Units => "Units",
            Group::NewJobs => "New jobs",
            Group::ToolLibraries => "Tool libraries",
            Group::Machines => "Machines",
            Group::Files => "Files and folders",
            Group::About => "About PathCraft",
        }
    }

    /// What the group is for, under its heading.
    pub fn about(self) -> &'static str {
        match self {
            Group::General => "How PathCraft starts and keeps your work.",
            Group::Appearance => "When tooltips show and what they say.",
            Group::Units => {
                "Lengths and feeds in the editors, the status bar, the job tree and the 3D \
                 view; the job, its commands and its G-code stay in mm, and the program's \
                 units are the machine's."
            }
            Group::NewJobs => {
                "What a new setup and a new operation start with. The job keeps the values: a \
                 job and its program never change with these preferences."
            }
            Group::ToolLibraries => {
                "Your tool libraries, the files of the configuration folder's tool-libraries. \
                 A job keeps its own copies of its tools: removing a library never changes a \
                 job or its program."
            }
            Group::Machines => {
                "The machine library, the machine a new job is for, and the G-code sender Send \
                 to machine starts."
            }
            Group::Files => "Where the file dialogs start, and where PathCraft keeps its settings.",
            Group::About => "PathCraft's version and licence, and the fonts built into it.",
        }
    }
}

/// One row of the dialog: its group, its accessibility label (before any unit) and the words
/// the search finds it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub group: Group,
    pub label: &'static str,
    pub words: &'static str,
}

/// The rows' labels that are not those of other modules.
pub const LIBRARY_LIST: &str = "Tool libraries";
pub const NEW_LIBRARY: &str = "New library name";
pub const ADD_LIBRARY: &str = "Add library";
pub const LIBRARY_FOLDER: &str = "Tool libraries folder";
pub const OPEN_LIBRARY_FOLDER: &str = "Open tool libraries folder";
pub const MACHINE_LIST: &str = "Machine library";
pub const CONFIG_FOLDER: &str = "Configuration folder";
pub const OPEN_CONFIG_FOLDER: &str = "Open configuration folder";
pub const JOBS_FOLDER: &str = "Jobs";
pub const PARTS_FOLDER: &str = "Parts";
pub const ABOUT_VERSION: &str = "Version and licence";
pub const ABOUT_FONTS: &str = "Built-in fonts";
/// The search field.
pub const SEARCH: &str = "Search preferences";
/// What the dialog says when nothing matches the search.
pub const NO_MATCH: &str = "No preference matches";
/// The confirmation of *Remove*.
pub const REMOVE_CONFIRM: &str = "Remove library";
pub const REMOVE_KEEP: &str = "Keep library";

/// The start of a library's own buttons' labels ([`move_up`], [`move_down`], [`remove`]).
pub const LIBRARY_BUTTON: &str = "Tool library ";

/// A library's own buttons and its check box, by its name.
pub fn move_up(name: &str) -> String {
    format!("{LIBRARY_BUTTON}{name}: move up")
}
pub fn move_down(name: &str) -> String {
    format!("{LIBRARY_BUTTON}{name}: move down")
}
pub fn remove(name: &str) -> String {
    format!("{LIBRARY_BUTTON}{name}: remove…")
}

/// The start of a group's entry's label ([`group_label`]).
pub const GROUP_ENTRY: &str = "Preferences: ";
pub fn use_in_new_jobs(name: &str) -> String {
    format!("Use {name} in new jobs")
}

/// A group's entry in the list, by its accessibility label.
pub fn group_label(g: Group) -> String {
    format!("{GROUP_ENTRY}{}", g.title())
}

/// Every row of the dialog.
pub const ROWS: &[Row] = &[
    Row {
        group: Group::General,
        label: super::new_job::OPEN_LAST,
        words: "open last job start recent",
    },
    Row {
        group: Group::General,
        label: super::AUTOSAVE,
        words: "autosave save recover recovery crash minutes",
    },
    Row {
        group: Group::Appearance,
        label: super::TOOLTIPS,
        words: "tooltip delay hover",
    },
    Row {
        group: Group::Appearance,
        label: super::HINTS,
        words: "hints fields help tooltip",
    },
    Row {
        group: Group::Units,
        label: super::UNITS,
        words: "mm inch inches millimetres lengths feeds",
    },
    Row {
        group: Group::NewJobs,
        label: super::MATERIAL,
        words: "stock material setup aluminium plastic wood pcb kind",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_job::ORIGIN,
        words: "origin setup stock corner top centre center work offset zero",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_job::FIT_MARGIN,
        words: "fit to part margin stock size",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::RETRACT,
        words: "new operation retract keep down full linking",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::ENTRY,
        words: "new operation entry plunge ramp helix angle radius",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::LEAD_IN,
        words: "new operation lead-in lead in arc line radius length",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::LEAD_OUT,
        words: "new operation lead-out lead out arc line radius length",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::ALLOWANCE_XY,
        words: "new operation allowance walls stock to leave",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::ALLOWANCE_Z,
        words: "new operation allowance floors stock to leave",
    },
    Row {
        group: Group::NewJobs,
        label: super::new_op::STEPOVER,
        words: "new operation stepover step over diameter",
    },
    Row {
        group: Group::ToolLibraries,
        label: LIBRARY_LIST,
        words: "tool library libraries order move up down remove default new job",
    },
    Row {
        group: Group::ToolLibraries,
        label: NEW_LIBRARY,
        words: "tool library add new",
    },
    Row {
        group: Group::ToolLibraries,
        label: LIBRARY_FOLDER,
        words: "tool library folder open configuration",
    },
    Row {
        group: Group::Machines,
        label: super::MACHINE,
        words: "default machine new job",
    },
    Row {
        group: Group::Machines,
        label: MACHINE_LIST,
        words: "machines library dialect controller",
    },
    Row {
        group: Group::Machines,
        label: crate::send::SENDER,
        words: "send to machine sender gcode program command line start file",
    },
    Row {
        group: Group::Files,
        label: JOBS_FOLDER,
        words: "jobs folder open save as dialog",
    },
    Row {
        group: Group::Files,
        label: PARTS_FOLDER,
        words: "parts folder import dialog",
    },
    Row {
        group: Group::Files,
        label: CONFIG_FOLDER,
        words: "configuration settings folder open",
    },
    Row {
        group: Group::About,
        label: ABOUT_VERSION,
        words: "about version licence license mit apache",
    },
    Row {
        group: Group::About,
        label: ABOUT_FONTS,
        words: "about fonts hershey ems ofl open font engraving text licence license notice",
    },
];

/// The *About PathCraft* group (M2l.25): read-only text, the version and licence, and the fonts
/// PathCraft carries (D153, D163) with the Hershey Fonts notice and the EMS fonts' Open Font
/// License in full, as both ask to be distributed with the font data.
pub(super) fn about_rows(ui: &mut Ui, filter: &mut Filter<'_>) {
    use pathcraft_engine::bundled_fonts;
    if filter.show(ABOUT_VERSION) {
        theme::title(ui, ABOUT_VERSION);
        theme::label(ui, about_version());
        ui.add_space(theme::space::M);
    }
    if filter.show(ABOUT_FONTS) {
        theme::title(ui, ABOUT_FONTS);
        theme::label(ui, about_fonts());
        ui.add_space(theme::space::S);
        for text in [bundled_fonts::HERSHEY_NOTICE, bundled_fonts::EMS_OFL] {
            ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
            ui.add_space(theme::space::S);
        }
    }
}

/// What the *About PathCraft* group says of the built-in fonts, above their notice.
pub fn about_fonts() -> String {
    format!(
        "Engraved text can use these single-line fonts without a font folder: {}. A font of \
         the same name in PATHCRAFT_FONTS_DIR is used in their place.",
        pathcraft_engine::bundled_fonts::stems().join(", ")
    )
}

/// The version and licence line of the *About PathCraft* group.
pub fn about_version() -> String {
    format!(
        "PathCraft {}, under MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE, NOTICE and \
         ATTRIBUTION.md, in the licences folder of every package).",
        env!("CARGO_PKG_VERSION")
    )
}

/// Whether every word of `query` is found in the row's group title, label or words.
pub fn matches(query: &str, row: &Row) -> bool {
    let hay = format!("{} {} {}", row.group.title(), row.label, row.words).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|w| hay.contains(w))
}

/// The groups with a row the search finds, in the dialog's order (all of them for no search).
pub fn groups_matching(query: &str) -> Vec<Group> {
    Group::ALL
        .into_iter()
        .filter(|g| ROWS.iter().any(|r| r.group == *g && matches(query, r)))
        .collect()
}

/// Which rows of a group are drawn: those the search finds; each drawn row is noted
/// ([`super::PrefsState::drawn`], for the tests).
pub(crate) struct Filter<'a> {
    query: &'a str,
    pub drawn: &'a mut Vec<&'static str>,
}

impl<'a> Filter<'a> {
    pub fn new(query: &'a str, drawn: &'a mut Vec<&'static str>) -> Self {
        Filter { query, drawn }
    }

    /// The search.
    pub fn query(&self) -> &str {
        self.query
    }

    /// Whether the row labelled `label` is drawn; noted when it is. A label that is no row of
    /// [`ROWS`] is never drawn, and is noted all the same, so the tests that hold the dialog
    /// to the table fail on it (`every_group_draws_its_rows`).
    pub fn show(&mut self, label: &'static str) -> bool {
        match ROWS.iter().find(|r| r.label == label) {
            None => {
                self.drawn.push(label);
                false
            }
            Some(r) if matches(self.query, r) => {
                self.drawn.push(label);
                true
            }
            Some(_) => false,
        }
    }
}

/// One library as the group shows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LibraryRow {
    pub name: String,
    pub tools: usize,
    /// Its file in the folder; `None` while it is not stored.
    pub file: Option<String>,
}

/// What the dialog's user asked of the libraries this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibraryAction {
    Add(String),
    Remove(String),
    OpenFolder(String),
}

/// The group list on the left: the groups the search finds; a click chooses one.
pub(crate) fn group_list(ui: &mut Ui, shown: &[Group], chosen: &mut Group) {
    ui.vertical(|ui| {
        ui.set_width(170.0);
        for g in shown {
            let selected = *chosen == *g;
            let r = ui.add(egui::Button::selectable(selected, g.title()));
            let label = group_label(*g);
            r.widget_info(move || {
                egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label.clone())
            });
            if r.clicked() {
                *chosen = *g;
            }
        }
    });
}

/// The heading of the chosen group.
pub(crate) fn heading(ui: &mut Ui, g: Group) {
    theme::heading(ui, g.title());
    ui.add(egui::Label::new(egui::RichText::new(g.about()).weak()).wrap());
    ui.add_space(theme::space::S);
}

/// The *Tool libraries* group's rows; what the user asked of the libraries, if anything.
pub(super) fn libraries_ui(
    ui: &mut Ui,
    filter: &mut Filter<'_>,
    draft: &mut Draft,
    libraries: &[LibraryRow],
    folder: Option<&str>,
) -> Option<LibraryAction> {
    let mut action = None;
    // The draft's order: the libraries it names, then the others in file order.
    let mut order: Vec<String> = draft
        .lib_order
        .iter()
        .filter(|n| libraries.iter().any(|l| &l.name == *n))
        .cloned()
        .collect();
    for l in libraries {
        if !order.contains(&l.name) {
            order.push(l.name.clone());
        }
    }
    if filter.show(LIBRARY_LIST) {
        theme::field_row(
            ui,
            theme::FieldRow::new(LIBRARY_LIST).about(
                "In the order PathCraft lists them; a ticked library is one a new job uses \
                 (its names, never its tools)",
            ),
            |ui, _| {
                ui.vertical(|ui| {
                    if order.is_empty() {
                        ui.weak("No tool library yet");
                    }
                    let last = order.len().saturating_sub(1);
                    let mut moved: Option<(usize, usize)> = None;
                    for (i, name) in order.iter().enumerate() {
                        let Some(lib) = libraries.iter().find(|l| &l.name == name) else {
                            continue;
                        };
                        ui.horizontal(|ui| {
                            let mut on = draft.new_job_libraries.contains(name);
                            let label = use_in_new_jobs(name);
                            let r = ui.add(egui::Checkbox::without_text(&mut on));
                            let (l, v) = (label.clone(), on);
                            r.widget_info(move || {
                                egui::WidgetInfo::selected(egui::Role::CheckBox, true, v, l.clone())
                            });
                            if r.changed() {
                                if on {
                                    draft.new_job_libraries.push(name.clone());
                                } else {
                                    draft.new_job_libraries.retain(|n| n != name);
                                }
                            }
                            ui.label(egui::RichText::new(name).strong());
                            let file = lib.file.as_deref().unwrap_or("not stored yet");
                            ui.weak(format!("{} tools · {file}", lib.tools));
                            let up = ui
                                .add_enabled(i > 0, ActionButton::new(&move_up(name)).small())
                                .on_hover_text("Lists it one place earlier");
                            if up.clicked() {
                                moved = Some((i, i - 1));
                            }
                            let down = ui
                                .add_enabled(i < last, ActionButton::new(&move_down(name)).small())
                                .on_hover_text("Lists it one place later");
                            if down.clicked() {
                                moved = Some((i, i + 1));
                            }
                            let rm = ui
                                .add_enabled(
                                    lib.file.is_some(),
                                    ActionButton::new(&remove(name)).small(),
                                )
                                .on_hover_text(
                                    "Sets its file aside (renamed, not deleted), after you \
                                     confirm",
                                )
                                .on_disabled_hover_text(
                                    "It is not stored in a file yet: there is nothing to set \
                                     aside",
                                );
                            if rm.clicked() {
                                draft.confirm_remove = Some(name.clone());
                            }
                        });
                    }
                    if let Some((a, b)) = moved {
                        order.swap(a, b);
                    }
                });
            },
        );
        if let Some(name) = draft.confirm_remove.clone() {
            theme::status(
                ui,
                theme::Severity::Warning,
                format!(
                    "Remove the tool library `{name}`? Its file is set aside (renamed, not \
                     deleted). Jobs that use it keep their own copies of its tools; \
                     opening them gives a notice that the library is missing."
                ),
            );
            ui.horizontal(|ui| {
                if ui
                    .add(ActionButton::new(REMOVE_CONFIRM).icon(Icon::Remove))
                    .clicked()
                {
                    action = Some(LibraryAction::Remove(name.clone()));
                    draft.confirm_remove = None;
                }
                if theme::button(ui, REMOVE_KEEP).clicked() {
                    draft.confirm_remove = None;
                }
            });
        }
    }
    draft.lib_order = order;
    if filter.show(NEW_LIBRARY) {
        theme::field_row(
            ui,
            theme::FieldRow::new(NEW_LIBRARY).about("An empty library, stored in its own file"),
            |ui, w| {
                ui.horizontal(|ui| {
                    theme::text_edit(
                        ui,
                        &mut draft.new_library,
                        NEW_LIBRARY,
                        "name",
                        (w - 120.0).max(60.0),
                    );
                    let name = draft.new_library.trim().to_owned();
                    let r = ui
                        .add_enabled(!name.is_empty(), ActionButton::new(ADD_LIBRARY).small())
                        .on_hover_text("Adds the library now (its file is written at once)")
                        .on_disabled_hover_text("Type the new library's name first");
                    if r.clicked() {
                        action = Some(LibraryAction::Add(name));
                        draft.new_library.clear();
                    }
                });
            },
        );
    }
    if filter.show(LIBRARY_FOLDER) {
        let dir = folder.map(|f| format!("{f}/{}", pathcraft_engine::libraries::LIBRARY_DIR));
        if let Some(a) = folder_row(ui, LIBRARY_FOLDER, OPEN_LIBRARY_FOLDER, dir) {
            action = Some(a);
        }
    }
    action
}

/// A folder's row: its path and a button that shows it in the file manager.
pub(crate) fn folder_row(
    ui: &mut Ui,
    label: &str,
    button: &str,
    dir: Option<String>,
) -> Option<LibraryAction> {
    let mut action = None;
    theme::field_row(ui, theme::FieldRow::new(label), |ui, _| {
        ui.vertical(|ui| {
            let shown = dir
                .clone()
                .unwrap_or_else(|| "No settings folder here".to_owned());
            ui.add(egui::Label::new(&shown).wrap());
            let r = ui
                .add_enabled(dir.is_some(), ActionButton::new(button).small())
                .on_hover_text("Shows the folder in the file manager")
                .on_disabled_hover_text("The settings are kept in no folder here");
            if r.clicked()
                && let Some(d) = &dir
            {
                action = Some(LibraryAction::OpenFolder(d.clone()));
            }
        });
    });
    action
}

/// The machine library, read-only: each machine's id, name and controller.
/// A machine's heads from `machine.list` (M2m.15) in words: "spindle", "spindle + laser";
/// "heads not known" for a summary without them.
pub(crate) fn heads_text(m: &serde_json::Value) -> String {
    let heads: Vec<&str> = m["heads"]
        .as_array()
        .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
        .unwrap_or_default();
    if heads.is_empty() {
        "heads not known".to_owned()
    } else {
        heads.join(" + ")
    }
}

pub(crate) fn machine_list(ui: &mut Ui, machines: &[serde_json::Value]) {
    theme::field_row(
        ui,
        theme::FieldRow::new(MACHINE_LIST).about("The machines a job can be for"),
        |ui, _| {
            ui.vertical(|ui| {
                if machines.is_empty() {
                    ui.weak("The machine library is empty");
                }
                for m in machines {
                    let id = m["id"].as_str().unwrap_or("?");
                    let name = m["name"].as_str().unwrap_or("");
                    let dialect = m["dialect"].as_str().unwrap_or("");
                    // The heads it carries (M2m.15): what its jobs can cut with.
                    ui.label(format!("{id} · {name} · {dialect} · {}", heads_text(m)));
                }
            });
        },
    );
}

#[cfg(test)]
mod tests;
