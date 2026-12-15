//! Feeds and speeds against the library (M2d.9, the owner's UI review 3): an operation's
//! editor compares the values a feed preset fills ([`super::preset_keys`]: the spindle speed,
//! the cut and plunge feeds, and the step down and stepover where the kind takes them from a
//! preset) with its tool's library preset for the setup's stock material.
//!
//! The operation's tool has a library tool when the library holds a tool with its id (M2d.8's
//! match, whether the job's copy is linked or changed; a library tool chosen in the editor is
//! its own). Under the Feeds and speeds fields, then:
//!
//! * where the operation's values differ from the library tool's preset for the material,
//!   *Load from library* ([`LOAD`]) puts the preset's values into the editor's fields, a
//!   pending change marked as every changed field is (M2d.5) that the editor's *Apply* sends
//!   as one `op.update` (one undo step), and *Save to library* ([`SAVE`]) writes the
//!   operation's values (as the fields hold them) as the library tool's preset for the
//!   material. Saving changes the user's library only, never the job or its tool, and is
//!   outside the job's undo, so a prompt asks first ([`CONFIRM`], [`CANCEL`]);
//! * where they match, no button: a note says so (the owner: "grayed out or hidden"); the
//!   row's note is a state, always shown under the fields ([`crate::form::Field::note`], kept
//!   by M2d.3 when the explanations went into tooltips);
//! * where the library tool has no preset for the material, only *Save as preset for
//!   <material>* (the same [`SAVE`] by its accessibility name);
//! * where the tool is not in the library, or the stock has no material, nothing.
//!
//! The values compare as the form reads and shows them: a field's text read as a number and
//! the preset's value both rounded as the form shows a number (three decimals, `mm`), so a
//! preset's 1.5875 mm step down agrees with the text its field shows; a stepover the kind takes
//! as a fraction of the diameter compares with the preset's millimetres over the diameter of
//! the operation's tool. A preset holds all five numbers, so a member the operation does not
//! carry (a profile's stepover, a drill's step down), or an empty optional field, keeps the
//! library preset's value, else the job tool's preset's for the material; with neither, *Save*
//! says why it cannot save. A field that agrees with the library keeps the library's exact
//! number. The saved preset is the user's: it carries no demo mark.
//!
//! In inches (M2c.5) the comparison and the save read the form's values in mm
//! ([`crate::form::Form::mm_values`]: an untouched field as its exact value), and *Load from
//! library* puts the preset's values in shown in inches, kept exact
//! ([`crate::form::Form::set_mm`]); the row's words and the prompt say their units.
//!
//! One place saves a preset: here. The job tool's inspector saves whole tools (*Update library
//! tool*, *Save to library*, M2d.8).

use super::material_text;
use super::preset_keys;
use super::preset_texts;
use super::tool_choice;
use crate::Shell;
use crate::form::FormButton;
use crate::icons::Icon;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::tool_library::PendingFeeds;
use crate::units::Units;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

/// *Load from library*'s accessibility name (it shows "Load from library").
pub const LOAD: &str = "Load feeds from library";
/// *Save to library*'s accessibility name (it shows "Save to library", or "Save as preset for
/// aluminium" where the library tool has no preset for the material).
pub const SAVE: &str = "Save feeds to library";
/// The prompt's buttons: the preset saved, or nothing.
pub const CONFIRM: &str = "Save the preset to the library";
pub const CANCEL: &str = "Cancel saving the preset";

/// The label of the row of buttons under the Feeds and speeds fields.
pub(crate) const ROW: &str = "Feeds from your tool library";

/// How an operation's feeds stand to its library tool's preset for the stock material.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LibraryFeeds {
    /// The library the tool is in, when the offered tool names it.
    pub library: Option<String>,
    /// The library tool's id.
    pub tool: String,
    /// The setup's stock material.
    pub material: Value,
    /// The material of the preset found when it is not the stock's own (M2h.2: one of the same
    /// class without a kind, or with another kind); `None` for the stock's own preset or none.
    pub preset_material: Option<Value>,
    /// The texts the library tool's preset for the material gives the form (field key → text);
    /// `None` when it has no preset for the material nor a close one (M2h.2).
    pub preset: Option<BTreeMap<String, String>>,
    /// The labels of the fields whose values differ from the preset, in form order.
    pub differing: Vec<String>,
    /// The preset *Save to library* writes, or why it cannot.
    pub save: Result<Value, String>,
}

impl LibraryFeeds {
    /// The operation's values are the library preset's: no button.
    pub fn matches(&self) -> bool {
        self.preset.is_some() && self.differing.is_empty()
    }
}

/// A field's text as the form reads it, rounded as the form shows a number; `None` for one
/// that is no finite number (empty, `abc`).
fn reading(text: &str) -> Option<String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(mm)
}

/// Whether two field texts hold the same value as the form reads and shows them.
pub(crate) fn same(a: &str, b: &str) -> bool {
    match (reading(a), reading(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.trim() == b.trim(),
    }
}

/// The label of the field a preset member fills.
fn label(member: &str) -> &'static str {
    match member {
        "rpm" => "Spindle (rpm)",
        "cut" => "Cut feed (mm/min)",
        "plunge" => "Plunge feed (mm/min)",
        "step_down" => "Step down (mm)",
        _ => "Stepover (× Ø)",
    }
}

/// What a preset member is in a sentence.
fn words(member: &str) -> &'static str {
    match member {
        "rpm" => "spindle speed",
        "cut" => "cut feed",
        "plunge" => "plunge feed",
        "step_down" => "step down",
        _ => "stepover",
    }
}

/// The members of a feed preset, in the format's order.
const MEMBERS: [&str; 5] = ["rpm", "cut", "plunge", "step_down", "step_over"];

/// A tool's preset for `material`, if it has one.
fn preset_for<'a>(tool: &'a Value, material: &Value) -> Option<&'a Value> {
    tool["presets"]
        .as_array()?
        .iter()
        .find(|p| super::same_material(&p["material"], material))
}

/// How the feeds of an operation of `kind` in setup `setup` of `job`, as its form holds them
/// (`values`, field key → text, its tool under `/tool`), stand to the user's `library`;
/// `None` when its tool has no library tool (a job tool from a library: the one it is linked
/// to; a job tool of the job's own: the one offered library tool of its id, none when several
/// libraries hold it) or the stock has no material.
pub(crate) fn library_feeds(
    job: &Value,
    library: &[Value],
    setup: usize,
    kind: &str,
    values: &BTreeMap<String, String>,
) -> Option<LibraryFeeds> {
    let choice = values.get("/tool")?.trim();
    // The library tool chosen; for a tool of the job, the one it is linked to (M2i.8), and
    // for a tool of the job's own, the library tool of its id.
    let lib = match tool_choice::library_id(choice) {
        Some(_) => tool_choice::chosen_library_tool(library, choice)?,
        None => {
            let own = job["tools"].as_array()?.iter().find(|t| t["id"] == choice);
            match own.and_then(|t| Some((t["library"].as_str()?, t))) {
                Some((name, t)) => {
                    let id = crate::tool_library::library_tool_id(t);
                    library
                        .iter()
                        .find(|l| l["library"] == name && l["id"] == id)?
                }
                // A tool of the job's own: the one offered library tool of its id. With
                // several (two libraries hold the id) it is no one's, and there is no row:
                // Save to library in the tool's inspector links it to one first.
                None => {
                    let mut same = library.iter().filter(|t| t["id"] == choice);
                    match (same.next(), same.next()) {
                        (Some(only), None) => only,
                        _ => return None,
                    }
                }
            }
        }
    };
    let id = lib["id"].as_str()?;
    let material = job["setups"].get(setup)?["stock"]["material"].clone();
    if material.is_null() {
        return None;
    }
    let entry = tool_choice::chosen_tool(job, library, choice)?;
    let d = entry["tool"]["measured_d"]
        .as_f64()
        .or_else(|| entry["tool"]["cutter"]["d"].as_f64())
        .filter(|d| d.is_finite() && *d > 0.0);
    // The library tool's preset by the closest material (M2h.2), as a new operation takes it.
    let found = super::preset_for_material(lib, &material);
    let lib_preset = found.map(|(p, _)| p);
    let preset = lib_preset.map(|p| preset_texts(p, kind, d));
    let preset_material = found
        .filter(|(_, how)| *how != super::MaterialMatch::Exact)
        .map(|(p, _)| p["material"].clone());
    let text = |key: &str| values.get(key).map_or("", |v| v.trim());
    let differing = match &preset {
        None => Vec::new(),
        Some(p) => preset_keys(kind)
            .into_iter()
            .filter(|(key, _)| p.get(key).is_some_and(|t| !same(text(key), t)))
            .map(|(_, member)| label(member).to_owned())
            .collect(),
    };
    let save = preset_to_save(
        kind,
        values,
        &material,
        d,
        lib_preset,
        preset_for(&entry, &material),
    );
    Some(LibraryFeeds {
        library: lib["library"].as_str().map(str::to_owned),
        tool: id.to_owned(),
        material,
        preset_material,
        preset,
        differing,
        save,
    })
}

/// The preset *Save to library* writes for an operation of `kind` whose form holds `values`
/// and whose tool has the diameter `d`: each member the operation carries from its field (the
/// library preset's exact number where the field agrees with it), the others from the library
/// preset `lib`, else from the job tool's preset `job`; `Err` says why it cannot.
fn preset_to_save(
    kind: &str,
    values: &BTreeMap<String, String>,
    material: &Value,
    d: Option<f64>,
    lib: Option<&Value>,
    job: Option<&Value>,
) -> Result<Value, String> {
    let keys = preset_keys(kind);
    let lib_texts = lib.map(|p| preset_texts(p, kind, d)).unwrap_or_default();
    let mut out = serde_json::Map::new();
    out.insert("material".to_owned(), material.clone());
    for member in MEMBERS {
        let field = keys
            .iter()
            .find(|(_, m)| *m == member)
            .map(|(key, _)| key.as_str())
            // A stepover as a fraction needs the diameter to become millimetres.
            .filter(|_| member != "step_over" || d.is_some());
        let text = field.and_then(|k| values.get(k)).map_or("", |v| v.trim());
        let kept = || {
            lib.and_then(|p| p[member].as_f64())
                .or_else(|| job.and_then(|p| p[member].as_f64()))
        };
        let value = match field {
            Some(key) if !text.is_empty() => {
                let typed = text
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("{} is no number: {text}", label(member)))?;
                let agrees = lib_texts.get(key).is_some_and(|t| same(text, t));
                match (agrees, lib.and_then(|p| p[member].as_f64())) {
                    (true, Some(v)) => v,
                    _ if member == "step_over" => {
                        let mm = typed * d.unwrap_or_default();
                        // Six decimals: no float noise (0.4 × 6.35) in the library file.
                        (mm * 1e6).round() / 1e6
                    }
                    _ => typed,
                }
            }
            // Required: the speed and the feeds.
            Some(_) if matches!(member, "rpm" | "cut" | "plunge") => {
                return Err(format!("Type the {} first", words(member)));
            }
            _ => kept().ok_or_else(|| {
                format!(
                    "A preset holds a {} too, which this operation does not give, and the \
                     tool has no preset for {} to keep one from: save from a pocket or a \
                     facing, or type it",
                    words(member),
                    material_text(material)
                )
            })?,
        };
        out.insert(member.to_owned(), json!(value));
    }
    Ok(Value::Object(out))
}

/// The row of buttons under an operation's Feeds and speeds fields for `feeds`, with its note;
/// `kept` says why the library cannot be kept (no settings store).
pub(crate) fn feeds_row(
    feeds: &LibraryFeeds,
    kept: Result<(), &str>,
    units: Units,
) -> crate::form::Field {
    let what = material_text(&feeds.material);
    // The preset compared with: the stock material's own, or the closest one (M2h.2).
    let found = feeds
        .preset_material
        .as_ref()
        .map_or_else(|| what.clone(), material_text);
    let tool = &feeds.tool;
    let save_why = match (&kept, &feeds.save) {
        (Err(why), _) => Some((*why).to_owned()),
        (_, Err(why)) => Some(why.clone()),
        _ => None,
    };
    let mut buttons = Vec::new();
    let note = match &feeds.preset {
        None => {
            buttons.push(FormButton {
                text: format!("Save as preset for {what}"),
                name: SAVE.to_owned(),
                icon: Icon::Save,
                tooltip: format!(
                    "Saves these values as your library tool {tool}'s preset for {what}, for \
                     the operations that use it next; asks first, since Undo does not take it \
                     back. The job does not change."
                ),
                why_not: save_why,
            });
            format!("Your library tool {tool} has no preset for {what}")
        }
        Some(_) if feeds.matches() => {
            format!("The same as your library tool {tool}'s preset for {found}")
        }
        Some(_) => {
            buttons.push(FormButton {
                text: "Load from library".to_owned(),
                name: LOAD.to_owned(),
                icon: Icon::Library,
                tooltip: format!(
                    "Puts your library tool {tool}'s preset for {found} into these fields; \
                     Apply sends them, Reset all drops them"
                ),
                why_not: None,
            });
            buttons.push(FormButton {
                text: "Save to library".to_owned(),
                name: SAVE.to_owned(),
                icon: Icon::Save,
                tooltip: if feeds.preset_material.is_some() {
                    format!(
                        "Saves these values as your library tool {tool}'s preset for {what}, a \
                         new one beside its preset for {found}; asks first, since Undo does \
                         not take it back. The job does not change."
                    )
                } else {
                    format!(
                        "Saves these values as your library tool {tool}'s preset for {what}, \
                         in place of the one it has; asks first, since Undo does not take it \
                         back. The job does not change."
                    )
                },
                why_not: save_why,
            });
            let differing: Vec<String> = feeds.differing.iter().map(|l| units.label(l)).collect();
            format!(
                "Not your library tool {tool}'s preset for {found}: {}",
                differing.join(", ")
            )
        }
    };
    crate::form::Field::new(ROW, "", crate::form::Kind::Buttons(buttons))
        .note(&note)
        .tooltip(
            "Your tool library's feed preset for the stock material, compared with these values \
             (M2d.9)",
        )
}

impl Shell {
    /// How the operation edited in form `key` (of `kind`, in setup `setup`) stands to its
    /// library tool's preset, from the form's values (or the operation's, before its form is
    /// loaded).
    pub(super) fn library_feeds_of(
        &mut self,
        key: &str,
        setup: usize,
        kind: &str,
        op: &Value,
        fields: &[crate::form::Field],
    ) -> Option<LibraryFeeds> {
        let job = self.ws.job.as_ref()?.job.clone();
        let library = self.offered_tools();
        let form = self.form_mut(key, op, fields);
        // In mm, as the library holds them (M2c.5).
        library_feeds(&job, &library, setup, kind, &form.mm_values())
    }

    /// A button of the row clicked: *Load from library* puts the preset's values into form
    /// `key` (pending, applied with the editor); *Save to library* asks before it saves.
    pub(super) fn library_feeds_pressed(
        &mut self,
        key: &str,
        pressed: &str,
        feeds: Option<&LibraryFeeds>,
    ) {
        let Some(feeds) = feeds else { return };
        match pressed {
            LOAD => {
                let Some(preset) = &feeds.preset else { return };
                if let Some(form) = self.ws.forms.get_mut(key) {
                    for (k, v) in preset {
                        form.set_mm(k, v);
                    }
                }
                self.repaint = true;
            }
            SAVE => {
                if let Ok(preset) = &feeds.save {
                    self.library.feeds = Some(PendingFeeds {
                        library: feeds.library.clone(),
                        tool: feeds.tool.clone(),
                        preset: preset.clone(),
                    });
                    self.repaint = true;
                }
            }
            _ => {}
        }
    }

    /// The save's prompt, while it waits: modal, over the whole window. It names the values
    /// saved and says the job does not change.
    pub(crate) fn feeds_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.library.feeds.clone() else {
            return;
        };
        let p = &pending.preset;
        let what = material_text(&p["material"]);
        let n = |m: &str| p[m].as_f64().map(mm).unwrap_or_default();
        let u = self.units();
        let l = |m: &str| p[m].as_f64().map(|x| u.num(x)).unwrap_or_default();
        let values = format!(
            "{} rpm, cut {} and plunge {} {}, step down {} {len}, stepover {} {len}",
            n("rpm"),
            l("cut"),
            l("plunge"),
            u.feed(),
            l("step_down"),
            l("step_over"),
            len = u.length(),
        );
        let tool = &pending.tool;
        // Two libraries may hold a tool of one id: the prompt names the library.
        let library = match &pending.library {
            Some(name) => format!(" of the library {name}"),
            None => String::new(),
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("save_feeds_prompt"))
            .frame(crate::tool_library::prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, format!("Save the preset for {what} to {tool}?"));
                ui.add_space(theme::space::S);
                ui.label(format!(
                    "The preset for {what} of tool {tool}{library} becomes: {values}. Its \
                     other presets stay; a job tool from that library tool takes it with the \
                     refresh that follows."
                ));
                theme::hint(
                    ui,
                    "Your library is outside the job's undo: Undo does not take this back.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(ActionButton::new(CONFIRM).icon(Icon::Save))
                        .on_hover_text("Saves the preset to your library (runs tools.check)")
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if theme::button(ui, CANCEL)
                        .on_hover_text("Your library stays as it is; nothing runs")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        if let Some(a) = answer {
            self.answer_feeds(a);
        }
    }
}

#[cfg(test)]
mod tests;
