//! The status bar and the export action (architecture §9.1, M2.5, M2b.23).
//!
//! The status bar always shows the display units (mm or in, the preference of M2c.5, which the
//! boxes are in), the bounding boxes of the part and the
//! stock, the machine, its controller dialect and its axes, and whether export is locked and
//! why (the third and first verification-visibility rules).
//!
//! **Export** writes the selected setup's program with `job.run` and an `output` path, the
//! engine's one write path for G-code: it generates, posts and verifies again and writes only
//! files the oracle passed (golden rule 1). The UI never writes G-code itself. The action is
//! locked while the setup is not calculated, or its last calculation has a `block` finding or
//! failed; since the job is then the job that was calculated, and the pipeline is
//! deterministic, the files written are the program the Verify and G-code tabs show, which the
//! export checks by its sha256.
//!
//! A program out of date (an operation or the setup changed since it was calculated) does not
//! lock export: Export asks first, "Program out of date – recalculate?" (D61, M2b.23,
//! [`crate::export`]). Wherever a reason that a calculation clears is shown (not calculated, out
//! of date), a *Calculate* button beside it calculates the setup as *Calculate setup* does.

use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::messages::Scope;
use crate::messages::code;
use crate::units::Units;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use crate::workspace::OpStatus;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The index of the export state in [`Shell::status_items`].
const EXPORT: usize = 6;

/// The status bar's slots, left to right: an item of [`Shell::status_items`] and its share of
/// the bar's width. The export state comes first, the one item that must always be readable;
/// then the machine, its dialect and axes, the units, the stock and the part.
const SLOTS: [(usize, f32); 7] = [
    (EXPORT, 0.28),
    (3, 0.19),
    (4, 0.10),
    (5, 0.08),
    (0, 0.07),
    (2, 0.14),
    (1, 0.14),
];

/// The status bar's *Calculate*, beside the export state when a calculation would clear its
/// reason (M2b.23). The Export tab has the ribbon's *Calculate setup* there, the program node
/// [`crate::editors::CALCULATE_PROGRAM`]; all three run what *Calculate setup* runs.
pub const CALCULATE: &str = "Calculate";

/// Why the selected setup's program is not simply exported (M2b.23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportBlock {
    /// Nothing is exported until this is fixed. `calculate`: a calculation clears it (the setup
    /// is not calculated yet), so *Calculate* is offered beside it.
    Locked { why: String, calculate: bool },
    /// The program is out of date: Export asks to recalculate first (D61), and *Calculate* is
    /// offered beside it.
    OutOfDate(String),
}

impl ExportBlock {
    /// The reason, in words.
    pub fn why(&self) -> &str {
        match self {
            ExportBlock::Locked { why, .. } | ExportBlock::OutOfDate(why) => why,
        }
    }

    /// Whether *Calculate* clears it.
    pub fn calculate(&self) -> bool {
        match self {
            ExportBlock::Locked { calculate, .. } => *calculate,
            ExportBlock::OutOfDate(_) => true,
        }
    }

    /// The export state as the status bar, the Export tab and the program node say it.
    pub fn text(&self) -> String {
        match self {
            ExportBlock::Locked { why, .. } => format!("Export locked: {why}"),
            ExportBlock::OutOfDate(why) => format!("Export asks to recalculate: {why}"),
        }
    }
}

/// The least width of the export state's slot, in points (or half of a narrower bar).
const EXPORT_MIN: f32 = 340.0;

/// The width of each of [`SLOTS`] in a bar `width` points wide with `gap` between slots: its
/// share of what the gaps leave, the export state at least [`EXPORT_MIN`] and the others
/// sharing the rest in their proportions. Fixed by the bar's width alone, never by the texts,
/// so nothing moves when a text changes.
pub fn slots(width: f32, gap: f32) -> [f32; 7] {
    let gaps = gap * (SLOTS.len() - 1) as f32;
    let free = (width - gaps).max(0.0);
    let export = (free * SLOTS[0].1).max(EXPORT_MIN.min(free * 0.5));
    let rest: f32 = SLOTS.iter().skip(1).map(|s| s.1).sum();
    let mut out = [0.0; 7];
    for (k, (o, s)) in out.iter_mut().zip(SLOTS).enumerate() {
        *o = if k == 0 {
            export
        } else {
            ((free - export) * s.1 / rest).floor()
        };
    }
    out
}

/// The job's machine as the status bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineInfo {
    pub id: String,
    pub name: String,
    pub dialect: String,
    pub axes: Vec<String>,
}

/// A length for display: at most three decimals, no trailing zeros.
pub fn mm(x: f64) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// `100 × 60 × 20 mm (X 0…100, Y 0…60, Z -21…-1)`.
pub fn box_text(b: &Bounds) -> String {
    box_text_in(b, Units::Mm)
}

/// [`box_text`] in `units` (M2c.5): `3.937 × 2.3622 × 0.7874 in (X 0…3.937, …)`.
pub fn box_text_in(b: &Bounds, u: Units) -> String {
    let n = |x: f64| u.num(x);
    let size: Vec<String> = (0..3).map(|i| n(b.max[i] - b.min[i])).collect();
    format!(
        "{} × {} × {} {} (X {}…{}, Y {}…{}, Z {}…{})",
        size[0],
        size[1],
        size[2],
        u.length(),
        n(b.min[0]),
        n(b.max[0]),
        n(b.min[1]),
        n(b.max[1]),
        n(b.min[2]),
        n(b.max[2])
    )
}

/// Is everything a setup's program depends on unchanged between the two jobs: the machine,
/// the parts, the setup with all its operations, and the tools they use?
fn same_setup(snapshot: &Value, current: &Value, setup_id: &str) -> bool {
    let setup_of = |j: &Value| -> Option<Value> {
        j["setups"]
            .as_array()?
            .iter()
            .find(|s| s["id"] == setup_id)
            .cloned()
    };
    let (Some(a), Some(b)) = (setup_of(snapshot), setup_of(current)) else {
        return false;
    };
    if a != b || snapshot["machine"] != current["machine"] || snapshot["parts"] != current["parts"]
    {
        return false;
    }
    let tool = |j: &Value, id: &Value| -> Option<Value> {
        j["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == *id)
            .cloned()
    };
    b["operations"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .all(|op| tool(snapshot, &op["tool"]) == tool(current, &op["tool"]))
}

impl Shell {
    /// Whether the open job is, for `setup`, the job its last calculation saw. Warnings stay
    /// visible while this holds ("until the job changes", §9.1), and export needs it.
    pub fn calc_current(&self, setup: &str) -> bool {
        match (&self.ws.job, self.ws.calcs.get(setup)) {
            (Some(j), Some(c)) => same_setup(&c.snapshot, &j.job, setup),
            _ => false,
        }
    }

    /// Why the selected setup's program is not simply exported: locked, or out of date (D61);
    /// `None` when Export writes it at once.
    pub fn export_block(&self) -> Option<ExportBlock> {
        let locked = |why: String| {
            Some(ExportBlock::Locked {
                why,
                calculate: false,
            })
        };
        let Some(j) = &self.ws.job else {
            return locked("no job open".to_owned());
        };
        let Some(setup) = self.setup.as_deref() else {
            return locked("the stock and origin are not chosen yet".to_owned());
        };
        let Some(i) = j.setup_index(setup) else {
            return locked(format!("no setup {setup}"));
        };
        // The setup is named once there are two (M2c.10).
        let quiet = self.quiet_setup();
        let named = self.setup_words(setup);
        let ops: Vec<String> = j
            .ops(i)
            .iter()
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        let statuses: Vec<OpStatus> = ops.iter().filter_map(|o| self.op_status(o)).collect();
        let enabled = statuses
            .iter()
            .filter(|s| **s != OpStatus::Disabled)
            .count();
        if enabled == 0 {
            let whose = if quiet { "the job" } else { named.as_str() };
            return locked(format!("{whose} has no enabled operations"));
        }
        let Some(calc) = self.ws.calcs.get(setup) else {
            return Some(ExportBlock::Locked {
                why: format!("{named} is not calculated yet"),
                calculate: true,
            });
        };
        let stale = statuses
            .iter()
            .filter(|s| **s == OpStatus::OutOfDate)
            .count();
        if stale > 0 {
            return Some(ExportBlock::OutOfDate(format!(
                "{stale} of {enabled} operations{} are out of date",
                if quiet {
                    String::new()
                } else {
                    format!(" of setup {setup}")
                }
            )));
        }
        if !self.calc_current(setup) {
            return Some(ExportBlock::OutOfDate(format!(
                "the job changed since {named} was calculated"
            )));
        }
        // In the Verify tab's words (D57): a program that passed, with warnings or without,
        // can be exported; one that failed or was not verified cannot (blocking findings lock,
        // and calculating the same job again does not change that).
        let verdict = calc.verdict();
        if verdict.passed() {
            None
        } else {
            locked(format!("{named} {}", verdict.words()))
        }
    }

    /// Why the selected setup's program cannot be exported; `None` when it can, at once or
    /// after the recalculation Export asks for while it is out of date (D61).
    pub fn export_lock(&self) -> Option<String> {
        match self.export_block()? {
            ExportBlock::Locked { why, .. } => Some(why),
            ExportBlock::OutOfDate(_) => None,
        }
    }

    /// The export state's colour: the warning colour while export is locked, otherwise the
    /// verdict's (a pass with warnings in the warning colour, D57).
    pub fn export_severity(&self) -> crate::theme::Severity {
        let verdict = self.setup.as_deref().and_then(|s| self.verdict(s));
        match (self.export_block(), verdict) {
            (None, Some(v)) => v.severity(),
            _ => crate::theme::Severity::Warning,
        }
    }

    /// The export state: why export is locked, or the verdict of what it would write.
    fn export_text(&self) -> String {
        let setup = self.setup.as_deref().unwrap_or_default();
        let named = self.setup_words(setup);
        match (self.export_block(), self.verdict(setup)) {
            (Some(b), _) => b.text(),
            (None, Some(v)) => format!("Export: {named} {}", v.words()),
            (None, None) => format!("Export: {named}"),
        }
    }

    /// The job's machine: the library's entry for a reference, or the inline machine.
    pub fn machine_info(&self) -> Option<MachineInfo> {
        let j = self.ws.job.as_ref()?;
        let id = j.machine_id()?.to_owned();
        let axes = |m: &Value| -> Vec<String> {
            m["axes"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x["name"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let inline = &j.job["machine"]["inline"];
        if inline.is_object() {
            return Some(MachineInfo {
                id,
                name: text(&inline["name"]),
                dialect: text(&inline["controller"]["dialect"]),
                axes: axes(inline),
            });
        }
        let m = self.ws.machines.iter().find(|m| m["id"] == id.as_str());
        Some(match m {
            Some(m) => MachineInfo {
                id,
                name: text(&m["name"]),
                dialect: text(&m["dialect"]),
                axes: axes(m),
            },
            // Not in the library: say so rather than guess its dialect.
            None => MachineInfo {
                name: "not in the machine library".to_owned(),
                id,
                dialect: String::new(),
                axes: Vec::new(),
            },
        })
    }

    /// The status bar's items, in order.
    pub fn status_items(&self) -> Vec<String> {
        let u = self.units();
        let mut out = vec![format!("Units: {}", u.length())];
        let loaded = match self.view.state() {
            // A job without a setup: its parts in the job frame (`setup` empty, M2b.10).
            ViewState::Ready(l) if self.setup.as_deref().unwrap_or_default() == l.setup => Some(l),
            _ => None,
        };
        let frame = match loaded.map(|l| l.frame) {
            Some(Frame::Job) => " in the job frame",
            _ => "",
        };
        out.push(match loaded.and_then(|l| l.part_bounds) {
            Some(b) => format!("Part: {}{frame}", box_text_in(&b, u)),
            None => "Part: none".to_owned(),
        });
        out.push(match loaded.and_then(|l| l.stock) {
            Some(b) => format!("Stock: {}", box_text_in(&b, u)),
            None => "Stock: none".to_owned(),
        });
        let m = self.machine_info();
        let or_none = |s: &str| {
            if s.is_empty() {
                "none".to_owned()
            } else {
                s.to_owned()
            }
        };
        out.push(match &m {
            Some(m) if m.name.is_empty() => format!("Machine: {}", m.id),
            Some(m) => format!("Machine: {} ({})", m.id, m.name),
            None => "Machine: none".to_owned(),
        });
        out.push(format!(
            "Dialect: {}",
            or_none(m.as_ref().map_or("", |m| m.dialect.as_str()))
        ));
        out.push(format!(
            "Axes: {}",
            or_none(&m.as_ref().map(|m| m.axes.join(" ")).unwrap_or_default())
        ));
        out.push(self.export_text());
        out
    }

    /// The status bar: one line of fixed slots ([`slots`]), the export state first. A text
    /// longer than its slot is cut with an ellipsis, the whole of it in its tooltip and its
    /// accessibility label; nothing wraps the bar taller (M2b.8, review C28).
    pub(crate) fn status_ui(&mut self, ui: &mut Ui) {
        use crate::theme;
        let items = self.status_items();
        let export_severity = self.export_severity();
        let gap = theme::space::L;
        let widths = slots(ui.available_width(), gap);
        let compact = theme::narrow(ui.ctx());
        // *Calculate* beside a reason a calculation clears (M2b.23), at the slot's right end.
        let calculate = self
            .export_block()
            .filter(ExportBlock::calculate)
            .and(self.setup.clone());
        let named = calculate.as_deref().map(|s| self.setup_words(s));
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (k, (&(item, _), width)) in SLOTS.iter().zip(widths).enumerate() {
                let text = items.get(item).map_or("", String::as_str);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, theme::size::BODY + 6.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(width);
                        if item == EXPORT {
                            let severity = export_severity;
                            match &named {
                                Some(named) => {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            clicked = calculate_button(ui, CALCULATE, named);
                                            ui.add_space(theme::space::XS);
                                            let rest = ui.available_width();
                                            theme::status_fit(
                                                ui,
                                                severity.icon(),
                                                severity.color(),
                                                text,
                                                rest,
                                            );
                                        },
                                    );
                                }
                                None => {
                                    theme::status_fit(
                                        ui,
                                        severity.icon(),
                                        severity.color(),
                                        text,
                                        width,
                                    );
                                }
                            }
                        } else {
                            // Below 1100 px the values alone ("grbl-1.1" for "Dialect:
                            // grbl-1.1"); the whole item is the tooltip and the label.
                            let shown = match text.split_once(": ") {
                                Some((_, value)) if compact => value,
                                _ => text,
                            };
                            let whole = text.to_owned();
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(shown).color(theme::color::LABEL),
                                )
                                .truncate()
                                .show_tooltip_when_elided(false),
                            )
                            .on_hover_text(text)
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Label, true, whole.clone())
                            });
                        }
                    },
                );
                if k + 1 < SLOTS.len() {
                    // The line between slots, in the middle of the gap.
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(gap, 16.0), egui::Sense::hover());
                    ui.painter().vline(
                        rect.center().x,
                        rect.y_range(),
                        egui::Stroke::new(1.0, theme::color::GROUP_STROKE),
                    );
                }
            }
        });
        if clicked && let Some(setup) = calculate {
            self.calculate(vec![setup]);
            self.repaint = true;
        }
    }

    /// The ribbon's Export tab: Export G-code… (the save dialog picks the file; locked with
    /// its reason, and a program out of date asks first, D61), the export state with *Calculate setup*
    /// beside a reason a calculation clears (M2b.23), and what the last export wrote.
    pub(crate) fn export_tab(&mut self, ui: &mut Ui) {
        use crate::ribbon::Size;
        use crate::theme::Severity;
        crate::theme::ribbon_group(ui, "Output", |ui| {
            let block = self.export_block();
            let lock = self.export_lock();
            // The native save dialog picks the output file (M2b.5); a path is never typed
            // (M2c.9).
            let picked = match &lock {
                Some(why) => Err(format!("Export locked: {why}")),
                None => self.dialog_ready().map_err(str::to_owned),
            };
            let picked_ = picked.as_ref().map(|_| ()).map_err(String::as_str);
            if crate::ribbon::ribbon_button(ui, "Export G-code…", Size::Large, picked_) {
                self.export_dialog();
            }
            crate::theme::ribbon_stack(ui, |ui| {
                match &block {
                    Some(b) if b.calculate() => {
                        // *Calculate setup* beside the reason it clears (M2b.23): the Toolpaths
                        // tab's button, never on screen with it.
                        let clicked = ui
                            .horizontal(|ui| {
                                let w = crate::theme::ribbon_text_width(ui.ctx());
                                let text = egui::RichText::new(b.text())
                                    .size(crate::theme::size::SMALL + 1.0);
                                let warn = Severity::Warning;
                                crate::theme::status_fit(ui, warn.icon(), warn.color(), text, w);
                                crate::ribbon::ribbon_button_tone(
                                    ui,
                                    "Calculate setup",
                                    Size::Small,
                                    crate::theme::Tone::Normal,
                                    Ok(()),
                                )
                            })
                            .inner;
                        if clicked && let Some(id) = self.setup.clone() {
                            self.calculate(vec![id]);
                        }
                    }
                    Some(b) => {
                        crate::theme::status_line(ui, Severity::Warning, b.text());
                    }
                    None => {
                        let setup = self.setup.as_deref().unwrap_or_default();
                        let words = self.verdict(setup).map(|v| v.words()).unwrap_or_default();
                        // A job of one setup names none (M2c.10).
                        let text = if self.quiet_setup() {
                            format!("Ready: program {words}")
                        } else {
                            format!("Ready: setup {setup} {words}")
                        };
                        crate::theme::status_line(ui, self.export_severity(), text);
                    }
                }
                match &self.panel.last_export {
                    Some(Ok(s)) => {
                        crate::theme::status_line(ui, Severity::Ok, s);
                    }
                    Some(Err(e)) => {
                        crate::theme::status_line(ui, Severity::Error, e);
                    }
                    None => {}
                }
            });
        });
        // Verifying a program from elsewhere is a CLI command (`pathcraft-cli verify`); the tab
        // offers it once the app has it (M2b.19).
    }

    /// *Export G-code*: writes the selected setup's verified program to the Export tab's path
    /// through `job.run` with `output`; the engine writes only files the oracle passed. A
    /// program out of date asks first (D61, [`crate::export`]); a locked one is refused.
    pub fn export(&mut self) {
        self.begin(Scope::Export(self.setup.clone().unwrap_or_default()));
        if !self.export_allowed() {
            return;
        }
        let (Some(setup), path) = (self.setup.clone(), self.panel.export_path.trim().to_owned())
        else {
            return;
        };
        if path.is_empty() {
            let text = "Choose the output file first: Export G-code…".to_owned();
            self.msgs.push(
                Severity::Error,
                code::NO_OUTPUT_PATH,
                text.clone(),
                None,
                None,
            );
            self.panel.last_export = Some(Err(text));
            return;
        }
        if let Some(ExportBlock::OutOfDate(why)) = self.export_block() {
            self.ask_recalculate(setup, why, crate::export::Via::Path(path));
            return;
        }
        self.write_export(&setup, &path);
    }

    /// False, with the reason in the Messages tab and the Export tab, while export is locked;
    /// a program out of date is allowed (Export asks first, D61).
    pub(crate) fn export_allowed(&mut self) -> bool {
        let Some(why) = self.export_lock() else {
            return true;
        };
        let text = format!("Export locked: {why}");
        self.msgs.push(
            Severity::Error,
            code::EXPORT_LOCKED,
            text.clone(),
            None,
            None,
        );
        self.panel.last_export = Some(Err(text));
        false
    }

    /// `job.run` with `output` for `setup`, whose program is current and passed: the engine
    /// generates, posts and verifies it again and writes what the oracle passed. The files
    /// written must be the program the G-code tab shows (their sha256); the toast names them
    /// (M2b.23).
    /// It runs off the UI thread where the front end has a worker ([`crate::busy`]).
    pub(crate) fn write_export(&mut self, setup: &str, path: &str) {
        let shown: Vec<String> = match self.calculation(setup) {
            Some(Ok(v)) => v["files"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|f| f["sha256"].as_str().unwrap_or_default().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let params = json!({ "session": true, "setup": setup, "output": path });
        let doing = format!("Exporting {}", self.setup_words(setup));
        self.drive(Next::Run(Run {
            id: "job.run".to_owned(),
            params,
            doing,
            then: Task::Export {
                setup: setup.to_owned(),
                shown,
            },
        }));
    }

    /// Applies the export's `job.run` result: the files written, checked against the program
    /// the G-code tab shows (`shown`, their sha256), or why nothing was written.
    pub(crate) fn export_written(
        &mut self,
        setup: &str,
        shown: &[String],
        result: Result<Value, pathcraft_engine::CommandError>,
    ) {
        match result {
            Ok(v) => {
                self.msgs.diagnostics(&v, "job.run");
                let files = v["value"]["files"].as_array().cloned().unwrap_or_default();
                let written: Vec<String> = files
                    .iter()
                    .map(|f| f["sha256"].as_str().unwrap_or_default().to_owned())
                    .collect();
                let names: Vec<String> = files
                    .iter()
                    .map(|f| {
                        format!(
                            "{} (T{}, {} lines)",
                            f["path"].as_str().unwrap_or_default(),
                            f["tool"],
                            f["lines"]
                        )
                    })
                    .collect();
                self.panel.last_export = Some(if written == shown {
                    self.exported(setup, &files);
                    Ok(format!(
                        "Wrote {}: {}",
                        self.setup_words(setup),
                        names.join(", ")
                    ))
                } else {
                    // Cannot happen while the pipeline is deterministic; never silent if it does.
                    let text = format!(
                        "Wrote {}: {}, but the files differ from the program the \
                         G-code tab shows; Calculate again and compare",
                        self.setup_words(setup),
                        names.join(", ")
                    );
                    self.msgs.push(
                        Severity::Error,
                        code::EXPORT_MISMATCH,
                        text.clone(),
                        None,
                        None,
                    );
                    Err(text)
                });
            }
            Err(e) => {
                self.panel.last_export = Some(Err(format!(
                    "Export failed: {}: {}; nothing was written",
                    e.code, e.message
                )));
                self.msgs.error(&e, "job.run");
            }
        }
    }
}

/// A small *Calculate* button beside an export reason a calculation clears (M2b.23), labelled
/// `label`, for the program `named` ([`Shell::setup_words`]: "setup top", or "the program"
/// while the setup is quiet, M2c.10); its tooltip says what it runs. True when it was clicked.
pub(crate) fn calculate_button(ui: &mut Ui, label: &str, named: &str) -> bool {
    use crate::icons::Icon;
    use crate::theme::ActionButton;
    let mut tip = match named.strip_prefix("setup ") {
        Some(_) => format!(
            "Calculates {named} as Calculate setup does: generates, posts and verifies its \
             program"
        ),
        None => format!("Calculates {named}: generates, posts and verifies it"),
    };
    if let Some(runs) = crate::actions::tooltip(label) {
        tip.push('\n');
        tip.push_str(&runs);
    }
    ui.add(ActionButton::new(label).icon(Icon::Calculate).small())
        .on_hover_text(tip)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_short_and_never_negative_zero() {
        assert_eq!(mm(100.0), "100");
        assert_eq!(mm(0.1 + 0.2), "0.3");
        assert_eq!(mm(-0.0001), "0");
        assert_eq!(mm(-1.25), "-1.25");
        assert_eq!(mm(f64::NAN), "NaN");
        let b = Bounds {
            min: [0.0, 0.0, -21.0],
            max: [100.0, 60.0, 0.0],
        };
        assert_eq!(box_text(&b), "100 × 60 × 21 mm (X 0…100, Y 0…60, Z -21…0)");
    }

    /// M2b.8: the slots fill the bar and no more, the export state's is the widest and at least
    /// its least width (or half of a narrower bar), and every slot has room.
    #[test]
    fn the_status_bar_slots_fill_one_line() {
        let gap = 12.0;
        for width in [784.0f32, 1083.0, 1264.0, 1904.0, 3824.0] {
            let w = slots(width, gap);
            let total: f32 = w.iter().sum::<f32>() + gap * 6.0;
            assert!(
                total <= width + 0.01 && total > width - 8.0,
                "{width}: {w:?}"
            );
            assert!(
                w[0] >= EXPORT_MIN.min((width - gap * 6.0) / 2.0) - 0.01,
                "{w:?}"
            );
            assert!(w.iter().skip(1).all(|x| *x < w[0] && *x >= 30.0), "{w:?}");
        }
        // Fixed by the width alone: the same widths every time.
        assert_eq!(slots(1264.0, gap), slots(1264.0, gap));
        assert_eq!(SLOTS.iter().filter(|s| s.0 == EXPORT).count(), 1);
        assert_eq!(SLOTS[0].0, EXPORT, "the export state first");
    }

    #[test]
    fn a_setup_is_current_while_what_it_depends_on_is_unchanged() {
        let job = json!({
            "machine": { "ref": { "id": "m" } },
            "parts": [],
            "tools": [{ "id": "t1", "tool": { "number": 1 } }, { "id": "t2", "tool": { "number": 2 } }],
            "setups": [{ "id": "top", "operations": [{ "id": "op-1", "tool": "t1" }] }],
        });
        assert!(same_setup(&job, &job, "top"));
        assert!(!same_setup(&job, &job, "missing"));
        let mut other_tool = job.clone();
        other_tool["tools"][1]["tool"]["number"] = json!(3);
        assert!(same_setup(&job, &other_tool, "top"), "an unused tool");
        let mut used_tool = job.clone();
        used_tool["tools"][0]["tool"]["number"] = json!(3);
        assert!(!same_setup(&job, &used_tool, "top"));
        let mut disabled = job.clone();
        disabled["setups"][0]["operations"][0]["enabled"] = json!(false);
        assert!(!same_setup(&job, &disabled, "top"));
        let mut machine = job.clone();
        machine["machine"] = json!({ "ref": { "id": "n" } });
        assert!(!same_setup(&job, &machine, "top"));
    }
}
