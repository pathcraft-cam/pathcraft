//! Nesting in the UI (M5.20, architecture §3 "Nesting", §9.1): the Geometry tab's *Nest* group
//! and its editor, which packs instances of the job's parts onto the active setup's stock with
//! `job.nest`.
//!
//! **Where it lives (D62).** *Nest parts…* is a ribbon tool, as *Add setup* is: it opens the
//! nesting editor of the active setup in the inspector ([`crate::Selection::Nest`]) and runs
//! nothing itself. The editor holds what nesting needs typed: for each part of the job its
//! number of copies and the turns it may take, the setup's gap, and the search's attempts and
//! seed. Its *Nest* ([`APPLY`]) runs one `job.nest` on the session's job, which stores the
//! placements, the gap and the turns that changed as one edit, one undo step: *Undo* takes the
//! whole nest back, and the earlier layout with it. The editor stays open afterwards, its fields
//! read again from the job, so that the parts can be nested once more.
//!
//! **What is sent.** A part with 1 or more copies is listed with them. A part with 0 is listed
//! with `copies: 0` when the setup machines it or it has instances: `job.nest` then places none
//! of it, and a part the setup machines stays where it lies, the copies packed around it (the
//! Messages tab names it). Other parts with 0 are left out. A part's turns are sent only when they differ from its
//! `nest_rotations` (an empty field keeps them; a part without any turns by quarter turns), the
//! gap only when it differs from the setup's, the attempts and the seed only when given (else
//! `job.nest`'s 16 attempts and the seed derived from the job). The shell reads the turns as
//! numbers and nothing else: what values mean (the copies' range, a gap below 0, turns that
//! are no finite numbers) is the command's to refuse, and its errors (`does_not_fit` naming
//! the instances that found no place, `nest_layout`, `invalid_params` at the field's
//! parameter) go to the Messages tab as every command's.
//!
//! **Off the UI thread.** `job.nest` is a long command ([`crate::busy::LONG`]): it runs where
//! it does not hold the window, the overlay over the job tree has *Cancel*, and a cancelled
//! nest changes nothing ([`Shell::nest_cancelled`]).
//!
//! **Instances in the 3D view.** Each instance is drawn at its placement (`view.scene` places
//! them); a click on one picks it by its id ([`crate::view3d::pick::Picked::Instance`]), selects
//! its part and outlines its box, and the hover label names it.

use crate::Selection;
use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::editors::Place;
use crate::editors::editor_heading_about;
use crate::form::Field;
use crate::form::Kind;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::Severity;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

/// The Geometry tab's button: it opens the nesting editor of the active setup.
pub const NEST: &str = "Nest parts…";
/// The editor's apply: one `job.nest`.
pub const APPLY: &str = "Nest the parts";
/// The editor's *Close* (M2g.5): it sends nothing; with changes not applied it asks first.
pub const CLOSE: &str = "Close nesting";
/// What an empty Turns field stands for when the part has none: `job.nest`'s quarter turns.
pub const QUARTER_TURNS: &str = "0, 90, 180, 270";
/// The attempts `job.nest` makes when none are given.
pub const DEFAULT_BUDGET: u32 = pathcraft_engine::commands::nest::DEFAULT_BUDGET;

/// What the ribbon button does, for its tooltip.
pub fn what(label: &str) -> Option<&'static str> {
    (label == NEST).then_some(
        "Opens the nesting editor in the inspector, for the stock the 3D view shows: how many \
         copies of each part to place on it, the turns they may take and the gap between them; Nest \
         packs them apart by the largest tool's diameter plus the gap, clear of clamps, and \
         stores where each copy goes (one change, which Undo takes back)",
    )
}

/// The editor's form key for setup `setup`.
pub(crate) fn form_key(setup: &str) -> String {
    format!("nest:{setup}")
}

/// The turns of a part as the Turns field shows them: `0, 180`; empty without
/// `nest_rotations`.
fn turns_text(part: &Value) -> String {
    part["nest_rotations"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(crate::form::number_text)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// The turns typed into a Turns field: numbers apart by commas or spaces. An error names the
/// first word that is no number.
pub fn parse_turns(text: &str) -> Result<Vec<f64>, String> {
    text.split([',', ' ', ';'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("`{w}` is no number of degrees"))
        })
        .collect()
}

/// The number of instances of part `id` in setup `setup` of `job`.
fn instances_of(setup: &Value, id: &str) -> usize {
    setup["nesting"]["instances"]
        .as_array()
        .map_or(0, |a| a.iter().filter(|i| i["part"] == id).count())
}

/// Whether an operation of `setup` machines part `id` (an operation without a part machines the
/// job's only part).
fn machined(job: &Value, setup: &Value, id: &str) -> bool {
    let only = job["parts"].as_array().is_some_and(|p| p.len() == 1);
    setup["operations"].as_array().is_some_and(|ops| {
        ops.iter().any(|op| match op["geometry"]["part"].as_str() {
            Some(p) => p == id,
            None => only,
        })
    })
}

/// The editor's values for setup `s` of `job`: per part its copies (its instances, else 1 when
/// an operation machines it, else 0) and its turns, and the setup's gap where it has one.
pub(crate) fn source(job: &Value, s: usize) -> Value {
    let setup = &job["setups"][s];
    let mut copies = Map::new();
    let mut turns = Map::new();
    for p in job["parts"].as_array().map_or(&[][..], Vec::as_slice) {
        let Some(id) = p["id"].as_str() else { continue };
        let n = match instances_of(setup, id) {
            0 if machined(job, setup, id) => 1,
            n => n,
        };
        copies.insert(id.to_owned(), json!(n));
        turns.insert(id.to_owned(), json!(turns_text(p)));
    }
    let mut v = json!({ "copies": copies, "turns": turns });
    if let Some(g) = setup["nesting"].get("gap") {
        v["gap"] = g.clone();
    }
    v
}

/// The editor's fields for the parts `parts`.
pub(crate) fn fields(parts: &[String]) -> Vec<Field> {
    let mut per_part = Vec::new();
    for id in parts {
        per_part.push(
            Field::new(
                &format!("Copies of {id}"),
                &format!("/copies/{id}"),
                Kind::Int { required: true },
            )
            .hint(
                "How many copies of the part to place on the stock; 0 places none, and a part \
                 the setup machines then stays where it lies, the copies packed around it",
            ),
        );
        per_part.push(
            Field::new(
                &format!("Turns of {id}"),
                &format!("/turns/{id}"),
                Kind::Text { required: false },
            )
            .hint("The turns (degrees) a copy may take, apart by commas: 0 keeps it as it lies")
            .default_text(QUARTER_TURNS),
        );
    }
    vec![
        Field::section("Parts", per_part),
        Field::num("Gap (mm)", "/gap")
            .hint(
                "The room left between two copies on top of the largest tool's diameter, which \
                 a profile between them cuts",
            )
            .default_text("0"),
        Field::section(
            "Search",
            vec![
                Field::new("Attempts", "/budget", Kind::Int { required: false })
                    .hint("How often the search may start again before it gives up")
                    .default_text(&DEFAULT_BUDGET.to_string()),
                Field::new("Seed", "/seed", Kind::Int { required: false })
                    .hint(
                        "The number the random search starts from: the same seed places the \
                         parts the same way",
                    )
                    .default_text("from the job"),
            ],
        ),
    ]
}

impl Shell {
    /// The setup *Nest parts…* would nest (the active one), or why it cannot.
    pub(crate) fn nest_why_not(&self) -> Result<String, String> {
        let j = self.ws.job.as_ref().ok_or("Open a job first")?;
        if j.ids("parts").is_empty() {
            return Err("Import a part first".to_owned());
        }
        let setup = self
            .setup
            .clone()
            .ok_or("Choose the stock and origin first")?;
        let s = j
            .setup_index(&setup)
            .ok_or("Choose the stock and origin first")?;
        if j.setups()
            .get(s)
            .is_none_or(|v| v["stock"]["shape"].get("box").is_none())
        {
            return Err(format!(
                "The stock{} is no box: copies are placed on a stock of a given size",
                self.of_setup(&setup)
            ));
        }
        Ok(setup)
    }

    /// *Nest parts…*: the nesting editor of the active setup in the inspector.
    pub(crate) fn open_nest(&mut self) {
        if let Ok(setup) = self.nest_why_not() {
            self.select(Selection::Nest(setup));
        }
    }

    /// The nesting editor of setup `setup` (module docs).
    pub(crate) fn nest_editor(&mut self, ui: &mut Ui, setup: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(s) = j.setup_index(setup) else {
            return;
        };
        let parts = j.ids("parts");
        let job = j.job.clone();
        let heading = if self.quiet_setup() {
            "Nest parts".to_owned()
        } else {
            format!("Nest parts · setup {setup}")
        };
        editor_heading_about(
            ui,
            Icon::Nest,
            &heading,
            Some(
                "Copies of the job's parts packed onto the stock by the search of job.nest, \
                 apart by the largest tool's diameter plus the gap; Nest stores where each \
                 copy goes, one change that Undo takes back",
            ),
        );
        let placed = job["setups"][s]["nesting"]["instances"]
            .as_array()
            .map_or(0, Vec::len);
        let state = match placed {
            0 => "No copies placed on the stock yet".to_owned(),
            1 => "1 copy placed on the stock".to_owned(),
            n => format!("{n} copies placed on the stock"),
        };
        theme::hint(ui, state);
        ui.add_space(theme::space::XS);
        let key = form_key(setup);
        let source = source(&job, s);
        let fields = fields(&parts);
        let (built, close) = self.form_ui_with(
            ui,
            &key,
            &source,
            &fields,
            &Place::Params,
            APPLY,
            Some(CLOSE),
        );
        if close {
            self.ws.forms.remove(&key);
            self.select(Selection::None);
            return;
        }
        let Some(values) = built else { return };
        match nest_params(&job, s, &parts, &source, &values) {
            Ok(params) => self.start_nest(setup, params),
            Err(why) => {
                self.msgs.push(
                    Severity::Error,
                    code::INVALID_FIELD,
                    format!("{why}; nothing was sent"),
                    None,
                    None,
                );
            }
        }
    }

    /// Runs `job.nest` with `params` for setup `setup`, off the UI thread.
    fn start_nest(&mut self, setup: &str, params: Value) {
        self.begin(Scope::Edit(form_key(setup)));
        let copies: u64 = params["parts"]
            .as_array()
            .map_or(0, |a| a.iter().filter_map(|p| p["copies"].as_u64()).sum());
        let doing = format!("Nesting {copies} copies");
        self.drive(Next::Run(Run {
            id: "job.nest".to_owned(),
            params,
            doing,
            then: Task::Nest {
                setup: setup.to_owned(),
            },
        }));
    }

    /// Applies `job.nest`'s result for setup `setup`: what it placed and kept in the Messages
    /// tab, and the job and the 3D view read again; its error in the Messages tab.
    pub(crate) fn nest_resume(&mut self, setup: &str, result: Result<Value, CommandError>) {
        match result {
            Ok(v) => {
                self.msgs.diagnostics(&v, "job.nest");
                let out = &v["value"];
                let n = out["instances"].as_array().map_or(0, Vec::len);
                let mm = |x: &Value| x.as_f64().map(crate::status_bar::mm);
                let closest = mm(&out["min_gap"])
                    .map(|g| format!(", the closest {g} mm"))
                    .unwrap_or_default();
                let attempts = match out["attempts"].as_u64() {
                    Some(1) => "1 attempt".to_owned(),
                    Some(k) => format!("{k} attempts"),
                    None => String::new(),
                };
                let text = format!(
                    "Placed {n} copies{} on the stock{}: at least {} mm apart{closest}; seed {}, \
                     {attempts}{}",
                    copies_by_part(out),
                    self.of_setup(setup),
                    mm(&out["separation"]).unwrap_or_default(),
                    out["seed"],
                    where_they_lie(out),
                );
                self.msgs
                    .push(Severity::Info, code::NESTED, text, None, None);
                self.refresh();
            }
            Err(e) => self.msgs.error(&e, "job.nest"),
        }
        self.repaint = true;
    }

    /// A cancelled `job.nest`: nothing was stored.
    pub(crate) fn nest_cancelled(&mut self, setup: &str) {
        let words = self.of_setup(setup);
        self.cancel_note(format!(
            "Nesting cancelled: the copies on the stock{words} stayed as they were"
        ));
    }
}

/// The parts of `job.nest`'s result `out` with their copies, in the order they come:
/// ` (4 of plate, 2 of block)`.
fn copies_by_part(out: &Value) -> String {
    let mut by: Vec<(&str, usize)> = Vec::new();
    for i in out["instances"].as_array().map_or(&[][..], Vec::as_slice) {
        let Some(p) = i["part"].as_str() else {
            continue;
        };
        match by.iter_mut().find(|(q, _)| *q == p) {
            Some((_, n)) => *n += 1,
            None => by.push((p, 1)),
        }
    }
    if by.is_empty() {
        return String::new();
    }
    let list: Vec<String> = by.iter().map(|(p, n)| format!("{n} of {p}")).collect();
    format!(" ({})", list.join(", "))
}

/// The parts machined where they lie (`job.nest`'s `fixed`), for the message: `; machined where
/// it lies, the copies around it: lid`.
fn where_they_lie(out: &Value) -> String {
    let fixed: Vec<&str> = out["fixed"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .collect();
    match fixed.as_slice() {
        [] => String::new(),
        [one] => format!("; {one} has no copy and is machined where it lies"),
        many => format!(
            "; {} have no copy and are machined where they lie",
            many.join(", ")
        ),
    }
}

/// The `job.nest` parameters for the editor's `values` (module docs, "What is sent"), or why
/// nothing can be sent.
fn nest_params(
    job: &Value,
    s: usize,
    parts: &[String],
    source: &Value,
    values: &Value,
) -> Result<Value, String> {
    let setup = &job["setups"][s];
    let mut list = Vec::new();
    for id in parts {
        let copies = values["copies"][id].as_u64().unwrap_or(0);
        if copies == 0 {
            if instances_of(setup, id) > 0 || machined(job, setup, id) {
                list.push(json!({ "part": id, "copies": 0 }));
            }
            continue;
        }
        let mut e = json!({ "part": id, "copies": copies });
        let text = values["turns"][id].as_str().unwrap_or_default().trim();
        if !text.is_empty() && text != source["turns"][id].as_str().unwrap_or_default() {
            let turns = parse_turns(text).map_err(|why| format!("Turns of {id}: {why}"))?;
            let now: Option<Vec<f64>> = job["parts"]
                .as_array()
                .and_then(|a| a.iter().find(|p| p["id"] == *id))
                .and_then(|p| p["nest_rotations"].as_array())
                .map(|a| a.iter().filter_map(Value::as_f64).collect());
            if now.as_deref() != Some(turns.as_slice()) {
                e["rotations"] = json!(turns);
            }
        }
        list.push(e);
    }
    if !list
        .iter()
        .any(|e| e["copies"].as_u64().is_some_and(|c| c > 0))
    {
        return Err("No part to nest: give a part 1 copy or more".to_owned());
    }
    let mut params = json!({
        "session": true,
        "setup": setup["id"],
        "parts": list,
    });
    if let Some(g) = values.get("gap").and_then(Value::as_f64)
        && setup["nesting"]["gap"].as_f64() != Some(g)
        && !(g == 0.0 && setup["nesting"].get("gap").is_none())
    {
        params["gap"] = json!(g);
    }
    for key in ["budget", "seed"] {
        if let Some(n) = values.get(key).filter(|v| v.is_u64()) {
            params[key] = n.clone();
        }
    }
    Ok(params)
}

#[cfg(test)]
#[path = "nest_tests.rs"]
mod tests;
