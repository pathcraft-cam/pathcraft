//! The status bar and the export action (architecture §9.1, M2.5).
//!
//! The status bar always shows the display units, the bounding boxes of the part and the
//! stock, the machine, its controller dialect and its axes, and whether export is locked and
//! why (the third and first verification-visibility rules).
//!
//! **Export** writes the selected setup's program with `job.run` and an `output` path, the
//! engine's one write path for G-code: it generates, posts and verifies again and writes only
//! files the oracle passed (golden rule 1). The UI never writes G-code itself. The action is
//! locked while the setup is not calculated, any operation of it is out of date, or its last
//! calculation has a `block` finding or failed; since the job is then the job that was
//! calculated, and the pipeline is deterministic, the files written are the program the Verify
//! and G-code tabs show, which the export checks by its sha256.

use crate::Shell;
use crate::findings::Level;
use crate::messages::Scope;
use crate::messages::code;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use crate::workspace::OpStatus;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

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
    let size: Vec<String> = (0..3).map(|i| mm(b.max[i] - b.min[i])).collect();
    format!(
        "{} × {} × {} mm (X {}…{}, Y {}…{}, Z {}…{})",
        size[0],
        size[1],
        size[2],
        mm(b.min[0]),
        mm(b.max[0]),
        mm(b.min[1]),
        mm(b.max[1]),
        mm(b.min[2]),
        mm(b.max[2])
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

    /// Why the selected setup's program cannot be exported; `None` when it can.
    pub fn export_lock(&self) -> Option<String> {
        let Some(j) = &self.ws.job else {
            return Some("no job open".to_owned());
        };
        let Some(setup) = self.setup.as_deref() else {
            return Some("the job has no setup".to_owned());
        };
        let Some(i) = j.setup_index(setup) else {
            return Some(format!("no setup {setup}"));
        };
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
            return Some(format!("setup {setup} has no enabled operations"));
        }
        let Some(calc) = self.ws.calcs.get(setup) else {
            return Some(format!("setup {setup} is not calculated yet"));
        };
        let stale = statuses
            .iter()
            .filter(|s| **s == OpStatus::OutOfDate)
            .count();
        if stale > 0 {
            return Some(format!(
                "{stale} of {enabled} operations of setup {setup} are out of date"
            ));
        }
        if !self.calc_current(setup) {
            return Some(format!(
                "the job changed since setup {setup} was calculated"
            ));
        }
        let blocks = calc.report.count(Level::Block);
        match &calc.outcome {
            Err((code, _)) if code == pathcraft_engine::commands::run::VERIFICATION_FAILED => Some(
                format!("verification of setup {setup} failed with {blocks} blocking findings"),
            ),
            Err((code, _)) => Some(format!("the calculation of setup {setup} failed ({code})")),
            Ok(_) if blocks > 0 => Some(format!("setup {setup} has {blocks} blocking findings")),
            Ok(_) => None,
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
        let mut out = vec!["Units: mm".to_owned()];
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
            Some(b) => format!("Part: {}{frame}", box_text(&b)),
            None => "Part: none".to_owned(),
        });
        out.push(match loaded.and_then(|l| l.stock) {
            Some(b) => format!("Stock: {}", box_text(&b)),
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
        out.push(match self.export_lock() {
            Some(why) => format!("Export locked: {why}"),
            None => format!(
                "Export: setup {} verified",
                self.setup.as_deref().unwrap_or_default()
            ),
        });
        out
    }

    pub(crate) fn status_ui(&mut self, ui: &mut Ui) {
        let items = self.status_items();
        ui.horizontal_wrapped(|ui| {
            let last = items.len().saturating_sub(1);
            for (i, item) in items.iter().enumerate() {
                if i == last && item.starts_with("Export locked") {
                    crate::theme::status(ui, crate::theme::Severity::Warning, item);
                } else if i == last {
                    crate::theme::status(ui, crate::theme::Severity::Ok, item);
                } else {
                    ui.label(egui::RichText::new(item).color(crate::theme::color::LABEL));
                }
                if i < last {
                    ui.separator();
                }
            }
        });
    }

    /// The ribbon's Export tab: Export G-code… (the save dialog picks the file), the output
    /// path with Export G-code beside it (both locked with their reason), and what the last
    /// export wrote.
    pub(crate) fn export_tab(&mut self, ui: &mut Ui) {
        use crate::ribbon::Size;
        use crate::theme::Severity;
        crate::theme::ribbon_group(ui, "Output", |ui| {
            let lock = self.export_lock();
            let enabled = match (&lock, self.panel.export_path.trim().is_empty()) {
                (Some(why), _) => Err(format!("Export locked: {why}")),
                (None, true) => Err("Type the output file's path first".to_owned()),
                (None, false) => Ok(()),
            };
            // The native save dialog picks the output file (M2b.5); the typed path stays.
            let picked = match &lock {
                Some(why) => Err(format!("Export locked: {why}")),
                None => self.dialog_ready().map_err(str::to_owned),
            };
            let picked_ = picked.as_ref().map(|_| ()).map_err(String::as_str);
            if crate::ribbon::ribbon_button(ui, "Export G-code…", Size::Large, picked_) {
                self.export_dialog();
            }
            let enabled_ = enabled.as_ref().map(|_| ()).map_err(String::as_str);
            crate::theme::ribbon_stack(ui, |ui| {
                ui.horizontal(|ui| {
                    crate::ribbon::labelled_text(
                        ui,
                        "Output file",
                        &mut self.panel.export_path,
                        260.0,
                    );
                    if crate::ribbon::ribbon_button(ui, "Export G-code", Size::Small, enabled_) {
                        self.export();
                    }
                });
                match lock {
                    Some(why) => {
                        crate::theme::status_line(
                            ui,
                            Severity::Warning,
                            format!("Export locked: {why}"),
                        );
                    }
                    None => {
                        let setup = self.setup.as_deref().unwrap_or_default();
                        crate::theme::status_line(
                            ui,
                            Severity::Ok,
                            format!("Ready: setup {setup} verified"),
                        );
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
        crate::theme::ribbon_group(ui, "Verify a file", |ui| {
            crate::theme::ribbon_stack(ui, |ui| {
                crate::theme::label(ui, "A program from elsewhere, against a job:");
                ui.label(
                    egui::RichText::new("pathcraft-cli verify file.nc --job job.json")
                        .monospace()
                        .color(crate::theme::color::LABEL),
                );
                crate::theme::hint_line(ui, "The command gcode.verify; not in the app yet");
            });
        });
    }

    /// Writes the selected setup's verified program to the Export tab's path through
    /// `job.run` with `output`; the engine writes only files the oracle passed.
    pub fn export(&mut self) {
        self.begin(Scope::Export(self.setup.clone().unwrap_or_default()));
        if let Some(why) = self.export_lock() {
            let text = format!("Export locked: {why}");
            self.msgs.push(
                Severity::Error,
                code::EXPORT_LOCKED,
                text.clone(),
                None,
                None,
            );
            self.panel.last_export = Some(Err(text));
            return;
        }
        let (Some(setup), path) = (self.setup.clone(), self.panel.export_path.trim().to_owned())
        else {
            return;
        };
        if path.is_empty() {
            let text = "Type the output file's path first".to_owned();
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
        let shown: Vec<String> = match self.calculation(&setup) {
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
        match self.call("job.run", params) {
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
                    Ok(format!("Wrote setup {setup}: {}", names.join(", ")))
                } else {
                    // Cannot happen while the pipeline is deterministic; never silent if it does.
                    let text = format!(
                        "Wrote setup {setup}: {}, but the files differ from the program the \
                         G-code tab shows; Calculate again and compare",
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
