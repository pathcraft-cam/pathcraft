//! A chip-load helper in the feeds (M2l.19, D154): the cut feed estimated from a chip load the
//! user types, the tool's flutes and the spindle speed, as feed = chip load × flutes × rpm.
//!
//! Under the Feeds and speeds fields of an operation's editor a row offers *Estimate the cut
//! feed…* ([`OPEN`]) while the operation's tool is a cutter with flutes. It opens a prompt over
//! the window that asks for the chip load (a length per tooth, in the display units) and shows
//! the estimate from the form's spindle speed as it stands, marked as an estimate ([`ESTIMATE`]).
//! The speed is held within the machine's spindle range and the feed at most the machine's
//! cutting feed (`feeds.max_cut`), each saying so when it is; without a machine the estimate is
//! not capped and says that. *Use the estimate* ([`USE`]) puts the feed, and a speed the range
//! changed, into the editor's fields as a pending change that the editor's *Apply* sends;
//! nothing is written before.
//!
//! PathCraft holds no chip loads of its own (D154: every preset value is the owner's, and rule 8
//! excludes vendor libraries): the field starts empty and the user types the value from the tool
//! maker's data.

use crate::Shell;
use crate::form::Field;
use crate::form::FormButton;
use crate::form::Kind;
use crate::icons::Icon;
use crate::status_bar::mm;
use crate::theme;
use crate::theme::ActionButton;
use crate::units::Units;
use serde_json::Value;

/// The row's button, by its accessibility name (it shows "Estimate the cut feed…").
pub const OPEN: &str = "Estimate the cut feed from a chip load";
/// The row's label.
pub(crate) const ROW: &str = "Feed from a chip load";
/// The prompt's chip-load field, before its units ("Chip load (mm per tooth)").
pub const CHIP_LOAD: &str = "Chip load";
/// The prompt's buttons: the estimate put into the fields, or nothing.
pub const USE: &str = "Use the estimate";
pub const CLOSE: &str = "Close the feed estimate";
/// The word the estimate carries wherever it is shown.
pub const ESTIMATE: &str = "Estimate";

/// What the machine allows: its spindle range (rpm) and its highest cutting feed (mm/min).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub min_rpm: f64,
    pub max_rpm: f64,
    pub max_cut: f64,
}

impl Limits {
    /// From a `machine.list` entry, or an inline machine (`spindle`, `feeds`); `None` when a
    /// value is missing or not finite.
    pub fn of(machine: &Value) -> Option<Limits> {
        let num = |v: &Value| v.as_f64().filter(|x| x.is_finite());
        let (min_rpm, max_rpm, max_cut) = match machine.get("spindle") {
            Some(s) => (
                num(&s["min_rpm"])?,
                num(&s["max_rpm"])?,
                num(&machine["feeds"]["max_cut"])?,
            ),
            None => (
                num(&machine["min_rpm"])?,
                num(&machine["max_rpm"])?,
                num(&machine["max_cut"])?,
            ),
        };
        (min_rpm <= max_rpm).then_some(Limits {
            min_rpm,
            max_rpm,
            max_cut,
        })
    }
}

/// An estimate: the speed it was made at and the feed, each with whether the machine changed it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// rpm.
    pub rpm: f64,
    /// The speed typed was outside the spindle range.
    pub rpm_capped: bool,
    /// mm/min.
    pub feed: f64,
    /// chip load × flutes × rpm was above the machine's highest cutting feed.
    pub feed_capped: bool,
}

/// feed = chip load × flutes × rpm (mm/min, from mm per tooth), the speed held within the
/// spindle range and the feed at most the cutting feed of `limits`; why not, for a chip load or
/// a speed that is no positive number or a tool without flutes.
pub(crate) fn estimate(
    chip_mm: f64,
    flutes: u32,
    rpm: f64,
    limits: Option<Limits>,
) -> Result<Estimate, String> {
    if !(chip_mm.is_finite() && chip_mm > 0.0) {
        return Err("Type the chip load: a length per tooth above 0".to_owned());
    }
    if flutes == 0 {
        return Err("The tool has no flutes to count".to_owned());
    }
    if !(rpm.is_finite() && rpm > 0.0) {
        return Err("Type the spindle speed first: the feed follows from it".to_owned());
    }
    let (rpm_used, rpm_capped) = match limits {
        Some(l) if rpm < l.min_rpm || rpm > l.max_rpm => (rpm.clamp(l.min_rpm, l.max_rpm), true),
        _ => (rpm, false),
    };
    let raw = chip_mm * f64::from(flutes) * rpm_used;
    let (feed, feed_capped) = match limits {
        Some(l) if raw > l.max_cut => (l.max_cut, true),
        _ => (raw, false),
    };
    if !(feed.is_finite() && feed > 0.0) {
        return Err("The estimate is no feed: check the chip load".to_owned());
    }
    Ok(Estimate {
        rpm: rpm_used,
        rpm_capped,
        feed,
        feed_capped,
    })
}

/// The row under the Feeds and speeds fields: its button, or why it cannot be used.
pub(crate) fn row(flutes: Option<u32>) -> Field {
    let why_not = match flutes {
        Some(0) => Some("The tool has no flutes to count".to_owned()),
        Some(_) => None,
        None => Some("Choose a tool first: the estimate counts its flutes".to_owned()),
    };
    Field::new(
        ROW,
        "",
        Kind::Buttons(vec![FormButton {
            text: "Estimate the cut feed…".to_owned(),
            name: OPEN.to_owned(),
            icon: Icon::Calculate,
            tooltip: "Chip load × flutes × spindle speed, within the machine's spindle range and \
                      cutting feed. An estimate: take the chip load from the tool maker's data."
                .to_owned(),
            why_not,
        }]),
    )
}

/// The prompt while it is open: the form it fills, what was typed, and what it reads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prompt {
    /// The editor's form (`op:<id>`, `new-op`).
    pub key: String,
    /// The chip load as typed, in the display units.
    pub text: String,
    pub flutes: u32,
    pub limits: Option<Limits>,
}

/// The flutes of the tool `choice` names (the job's or the library's, `tool_choice`); `None`
/// without one, or for a laser.
pub(crate) fn flutes_of(tool: Option<&Value>) -> Option<u32> {
    let n = tool?["tool"]["flutes"].as_u64()?;
    u32::try_from(n).ok()
}

impl Shell {
    /// The machine's limits for the open job: its inline machine's, or the library's entry
    /// of its id.
    pub(crate) fn machine_limits(&self) -> Option<Limits> {
        let j = self.ws.job.as_ref()?;
        let inline = &j.job["machine"]["inline"];
        if inline.is_object() {
            return Limits::of(inline);
        }
        let id = j.machine_id()?;
        self.ws
            .machines
            .iter()
            .find(|m| m["id"] == id)
            .and_then(Limits::of)
    }

    /// The flutes of the tool form `key` has chosen.
    pub(super) fn chip_load_flutes(&self, key: &str) -> Option<u32> {
        let j = self.ws.job.as_ref()?;
        let tool = self
            .ws
            .forms
            .get(key)?
            .values
            .get("/tool")?
            .trim()
            .to_owned();
        let library = self.offered_tools();
        flutes_of(super::tool_choice::chosen_tool(&j.job, &library, &tool).as_ref())
    }

    /// *Estimate the cut feed…* pressed in form `key` whose tool has `flutes`.
    pub(super) fn chip_load_pressed(&mut self, key: &str, flutes: Option<u32>) {
        let Some(flutes) = flutes.filter(|n| *n > 0) else {
            return;
        };
        self.ws.chip_load = Some(Prompt {
            key: key.to_owned(),
            text: String::new(),
            flutes,
            limits: self.machine_limits(),
        });
        self.repaint = true;
    }

    /// The estimate of the open prompt, from its chip load and its form's spindle speed.
    pub fn chip_load_estimate(&self) -> Option<Result<Estimate, String>> {
        let p = self.ws.chip_load.as_ref()?;
        Some(self.chip_load_estimate_with(p))
    }

    /// The prompt, while it is open: modal over the window.
    pub(crate) fn chip_load_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.ws.chip_load.clone() else {
            return;
        };
        if !self.ws.forms.contains_key(&p.key) {
            self.ws.chip_load = None;
            return;
        }
        let units = self.units();
        let label = format!("{CHIP_LOAD} ({} per tooth)", units.length());
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("chip_load_prompt"))
            .frame(crate::tool_library::prompt_frame())
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                theme::heading(ui, "Estimate the cut feed");
                ui.add_space(theme::space::S);
                theme::field_row(
                    ui,
                    theme::FieldRow::new(&label)
                        .about("From the tool maker's data for the material; PathCraft holds none"),
                    |ui, w| {
                        theme::text_edit(ui, &mut p.text, &label, "", w);
                    },
                );
                ui.label(format!("Flutes: {}", p.flutes));
                ui.add_space(theme::space::S);
                let shown = self.chip_load_estimate_with(&p);
                match &shown {
                    Ok(e) => {
                        for line in estimate_lines(e, p.limits, units) {
                            ui.label(line);
                        }
                    }
                    Err(why) => {
                        theme::hint(ui, why.as_str());
                    }
                }
                ui.add_space(theme::space::M);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(shown.is_ok(), ActionButton::new(USE).icon(Icon::Calculate))
                        .on_hover_text(
                            "Puts the feed (and a speed the spindle range changed) into the \
                             fields; Apply sends them",
                        )
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if theme::button(ui, CLOSE)
                        .on_hover_text("The fields stay as they are")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.chip_load_use(&p),
            Some(false) => self.ws.chip_load = None,
            None => self.ws.chip_load = Some(p),
        }
    }

    /// The estimate of prompt `p`: its chip load in the display units, its form's speed.
    fn chip_load_estimate_with(&self, p: &Prompt) -> Result<Estimate, String> {
        let rpm = self
            .ws
            .forms
            .get(&p.key)
            .and_then(|f| f.values.get("/feeds/rpm"))
            .and_then(|t| t.trim().parse::<f64>().ok())
            .unwrap_or(f64::NAN);
        let chip = p
            .text
            .trim()
            .parse::<f64>()
            .ok()
            .map_or(f64::NAN, |x| self.units().to_mm(x));
        estimate(chip, p.flutes, rpm, p.limits)
    }

    /// *Use the estimate*: the feed, and a speed the range changed, into the form's fields.
    fn chip_load_use(&mut self, p: &Prompt) {
        let Ok(e) = self.chip_load_estimate_with(p) else {
            return;
        };
        if let Some(form) = self.ws.forms.get_mut(&p.key) {
            form.set_mm("/feeds/cut", &mm(e.feed));
            if e.rpm_capped {
                form.set_mm("/feeds/rpm", &mm(e.rpm));
            }
        }
        self.ws.chip_load = None;
        self.repaint = true;
    }
}

/// The estimate in words, each line saying what the machine changed.
pub(crate) fn estimate_lines(e: &Estimate, limits: Option<Limits>, units: Units) -> Vec<String> {
    let mut out = vec![format!(
        "{ESTIMATE}: cut feed {} {} at {} rpm",
        units.num(e.feed),
        units.feed(),
        mm(e.rpm)
    )];
    match limits {
        None => {
            out.push("Not checked against a machine: the job names none PathCraft knows".to_owned())
        }
        Some(l) => {
            if e.rpm_capped {
                out.push(format!(
                    "The speed is held within the machine's spindle range, {} to {} rpm",
                    mm(l.min_rpm),
                    mm(l.max_rpm)
                ));
            }
            if e.feed_capped {
                out.push(format!(
                    "Lowered to the machine's highest cutting feed, {} {}",
                    units.num(l.max_cut),
                    units.feed()
                ));
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "chip_load_tests.rs"]
mod tests;
