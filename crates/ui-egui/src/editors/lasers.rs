//! The job's lasers in the app (M2m.3): a laser of the job's `lasers` edited, renamed and
//! removed as a tool is, a new one made in its editor or copied from the user's tool library.
//!
//! A laser is a node under *Tools* in the job tree ([`Selection::Laser`]); its editor applies
//! with one `job.edit` (a new Name renames it in the operations burning with it, through
//! `job.references`, one undo step), and the bin on its row removes it. *Add laser head* opens the
//! editor of a new laser ([`Selection::NewLaser`]): the New tool editor offers it on a machine
//! with a laser head, as do the Tools heading's menu and a new laser operation's editor when
//! the job has no laser. A laser of a tool library is copied into the job with one `job.edit`,
//! under its own id unless a tool or laser of the job has it (then the first free
//! `<id>-<n>`). A new laser's beam and power numbers are typed in: none is a default.

use super::Place;
use super::editor_heading;
use super::fields::laser_entry_fields;
use crate::Shell;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

/// The button that opens a new laser's editor (the New tool editor's on a machine with a laser
/// head, the Tools heading's menu, a laser operation's editor without a laser); it runs
/// nothing.
pub const ADD_LASER: &str = "Add laser head";
/// A new laser's add button.
pub const ADD_THE_LASER: &str = "Add the laser";
/// A laser's apply button.
pub const APPLY_LASER: &str = "Apply laser";
/// The new laser editor's cancel button; it runs nothing.
pub const CLOSE_NEW_LASER: &str = "Close new laser";
/// The start of the label of the button that copies a library's laser into the job: "Copy
/// laser diode from My tools".
pub const COPY_LIBRARY_LASER: &str = "Copy laser ";

/// The label of the button that copies laser `id` of library `library` into the job.
pub fn copy_label(id: &str, library: &str) -> String {
    format!("{COPY_LIBRARY_LASER}{id} from {library}")
}

/// The patch operation that appends `entry` to the job's lasers: the list itself while the job
/// has none (a job file leaves an empty `lasers` out).
fn append_laser(job: &Value, entry: Value) -> Value {
    if job["lasers"].is_array() {
        json!({ "op": "add", "path": "/lasers/-", "value": entry })
    } else {
        json!({ "op": "add", "path": "/lasers", "value": [entry] })
    }
}

/// The ids of the job's tools and lasers, which a laser's id must not repeat.
fn taken_ids(job: &Value) -> BTreeSet<String> {
    ["tools", "lasers"]
        .iter()
        .flat_map(|k| job[*k].as_array().into_iter().flatten())
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect()
}

impl Shell {
    /// Whether the job's machine has a laser head: an inline machine with a `laser`, or a
    /// machine of the library that `machine.list` says has one.
    pub(crate) fn machine_has_laser(&self) -> bool {
        let Some(j) = &self.ws.job else { return false };
        let m = &j.job["machine"];
        if m["inline"].is_object() {
            return m["inline"]["laser"].is_object();
        }
        let id = &m["ref"]["id"];
        self.ws
            .machines
            .iter()
            .any(|x| x["id"] == *id && x["laser"] == true)
    }

    /// The lasers of the user's tool libraries at hand, as `(library, laser)`.
    fn library_lasers(&self) -> Vec<(String, Value)> {
        self.libraries
            .iter()
            .flat_map(|l| l.lasers.iter().map(|x| (l.name.clone(), x.clone())))
            .collect()
    }

    /// A laser of the job (a node under Tools): its editor (`job.edit`); the bin on its row
    /// removes it.
    pub(super) fn laser_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.position("lasers", id) else {
            return;
        };
        let old = j.job["lasers"][i].clone();
        let fields = laser_entry_fields();
        let key = format!("laser:{id}");
        editor_heading(ui, Icon::LaserLine, &format!("Laser {id}"));
        if !self.machine_has_laser() {
            theme::status(
                ui,
                theme::Severity::Info,
                "The job's machine has no laser head: an operation burning with this laser \
                 needs a machine whose definition has a `laser` (Machine in the job tree).",
            );
        }
        let place = Place::At(format!("/lasers/{i}"));
        if let Some(new) = self.form_ui(ui, &key, &old, &fields, &place, APPLY_LASER) {
            // A renamed laser stays selected under its new Name, its operations renamed with it.
            self.patch_checked(&key, &fields, &place, &old, &new, &format!("laser {id}"));
        }
    }

    /// A laser's removal (the bin on its row and Delete): `job.edit` removing it. An
    /// operation burning with it keeps the edit from going through (its error is in the
    /// Messages tab).
    pub(crate) fn remove_laser(&mut self, id: &str) {
        let Some(i) = self.ws.job.as_ref().and_then(|j| j.position("lasers", id)) else {
            return;
        };
        self.begin(Scope::Edit(format!("laser:{id}")));
        self.edit(
            "job.edit",
            json!({
                "patch": [{ "op": "remove", "path": format!("/lasers/{i}") }],
                "summary": format!("remove laser {id}"),
            }),
        );
    }

    /// A new laser of the job: the lasers of the user's tool libraries to copy, then the
    /// editor of one of the user's own, every number of its beam to be typed in.
    pub(super) fn new_laser_editor(&mut self, ui: &mut Ui) {
        if self.ws.job.is_none() {
            return;
        }
        let fields = laser_entry_fields();
        let template = json!({ "laser": {} });
        editor_heading(ui, Icon::LaserLine, "New laser");
        if !self.machine_has_laser() {
            theme::status(
                ui,
                theme::Severity::Info,
                "The job's machine has no laser head: a laser operation needs a machine whose \
                 definition has a `laser` (Machine in the job tree).",
            );
        }
        let offered = self.library_lasers();
        let mut copy = None;
        if !offered.is_empty() {
            theme::label(ui, "From your tool library:");
            for (library, laser) in &offered {
                let id = laser["id"].as_str().unwrap_or_default();
                let what = laser["laser"]["name"].as_str().unwrap_or_default();
                let label = copy_label(id, library);
                if ui
                    .add(ActionButton::new(&label).icon(Icon::Library))
                    .on_hover_text(format!(
                        "{what}: copies it into the job's lasers, under its name unless a tool \
                         or laser of the job has it ({})",
                        crate::ribbon::runs(COPY_LIBRARY_LASER)
                    ))
                    .clicked()
                {
                    copy = Some((library.clone(), laser.clone()));
                }
            }
            theme::label(ui, "Or a laser of your own:");
        }
        if let Some((library, laser)) = copy {
            self.add_library_laser(&library, &laser);
            return;
        }
        let place = Place::Append("/lasers".to_owned());
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-laser",
            &template,
            &fields,
            &place,
            ADD_THE_LASER,
            Some(CLOSE_NEW_LASER),
        );
        if cancel {
            self.ws.forms.remove("new-laser");
            self.select(Selection::Tools);
            return;
        }
        let Some(laser) = built else { return };
        if !self.validated("new-laser", &fields, &place, &laser) {
            return;
        }
        let id = laser["id"].as_str().unwrap_or_default().to_owned();
        let Some(job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return;
        };
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [append_laser(&job, laser)],
                    "summary": format!("add laser {id}"),
                }),
            )
            .is_some()
        {
            self.ws.forms.remove("new-laser");
            self.select(Selection::Laser(id));
        }
    }

    /// A library's laser copied into the job's lasers (`job.edit`): its id and laser data,
    /// not the library's notes or demo mark; under a free id where the job has its own. The
    /// copy is selected.
    pub(crate) fn add_library_laser(&mut self, library: &str, laser: &Value) {
        let Some(job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return;
        };
        let id = laser["id"].as_str().unwrap_or_default();
        let new_id = crate::tool_library::free_id(id, &taken_ids(&job));
        let entry = json!({ "id": new_id, "laser": laser["laser"] });
        let summary = if new_id == id {
            format!("add laser {id} from the tool library {library}")
        } else {
            format!("add laser {id} from the tool library {library} as {new_id}")
        };
        self.begin(Scope::Edit("new-laser".to_owned()));
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [append_laser(&job, entry)],
                    "summary": summary,
                }),
            )
            .is_some()
        {
            self.ws.forms.remove("new-laser");
            self.select(Selection::Laser(new_id));
        }
    }

    /// The New tool editor's offer of a laser on a machine with a laser head: *Add laser head*
    /// opens the new laser's editor. Nothing on a machine without one.
    pub(super) fn offer_laser_ui(&mut self, ui: &mut Ui) {
        if !self.machine_has_laser() {
            return;
        }
        if ui
            .add(ActionButton::new(ADD_LASER).icon(Icon::LaserLine))
            .on_hover_text(
                "Or a laser head: the machine has one. Opens the editor of a new laser of the \
                 job, or copies one from your tool library (runs nothing itself)",
            )
            .clicked()
        {
            self.open_new_laser();
        }
    }

    /// The new laser's editor, opened afresh.
    pub(crate) fn open_new_laser(&mut self) {
        self.ws.forms.remove("new-laser");
        self.select(Selection::NewLaser);
    }
}
