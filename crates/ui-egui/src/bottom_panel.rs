//! The bottom panel (architecture §9.1, D42, M2.5), always visible, four tabs:
//!
//! * **Verify**: the findings of the selected setup's last calculation, grouped by severity,
//!   each with where it points; *Locate* selects its operation, centres the 3D view on its point
//!   and puts its G-code line in the G-code tab. Warnings stay listed until the job changes;
//!   *Acknowledge* marks them, it never hides them.
//! * **G-code**: the posted programs of the selected setup's last calculation (one per tool
//!   file), read-only, with the current line highlighted ([`Shell::set_gcode_line`], the hook
//!   playback uses, M2.6).
//! * **Commands**: every command the shell ran, as the CLI call and the MCP tool call, each
//!   copyable.
//! * **Messages**: the errors, warnings and notes of the actions, each explained, with a count
//!   badge ([`crate::messages`], M2b.3).
//!
//! Everything shown comes from commands the shell ran; nothing here generates or checks a
//! program.

use crate::BottomTab;
use crate::CommandRecord;
use crate::Shell;
use crate::findings::Finding;
use crate::findings::Level;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;

/// The bottom panel's own state.
#[derive(Debug, Default)]
pub(crate) struct Panel {
    /// The G-code tab: the file shown (index into the setup's files) and the current line
    /// (1-based) in it.
    pub gcode_file: usize,
    pub current_line: Option<usize>,
    /// Scroll the G-code tab to the current line when it is next drawn.
    pub scroll_to_line: bool,
    /// Byte ranges of the lines of the file shown, for the file with this key (setup, file
    /// index, sha256).
    lines: Option<(String, Vec<(usize, usize)>)>,
    /// The last text put on the clipboard, shown in the Commands tab.
    pub copied: Option<String>,
    /// The Export tab: where the program goes, and what the last export did.
    pub export_path: String,
    pub last_export: Option<Result<String, String>>,
}

/// Byte ranges of the lines of `text` (without line ends).
fn line_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let body = line.strip_suffix('\n').unwrap_or(line);
        let body = body.strip_suffix('\r').unwrap_or(body);
        out.push((start, start + body.len()));
        start = end;
    }
    out
}

impl CommandRecord {
    /// The same command as an MCP `tools/call` request's params: the tool is the id with `.`
    /// replaced by `_` (architecture §9, MCP).
    pub fn mcp_call(&self) -> String {
        let name = serde_json::Value::String(self.id.replace('.', "_"));
        let args = serde_json::to_string(&self.params).unwrap_or_else(|_| "{}".to_owned());
        format!(r#"{{"name":{name},"arguments":{args}}}"#)
    }
}

impl Shell {
    pub(crate) fn bottom_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for tab in BottomTab::ALL {
                let badge = (tab == BottomTab::Messages)
                    .then(|| self.messages_badge())
                    .flatten();
                let r = theme::tab(ui, self.bottom == tab, tab.label(), badge);
                let r = if tab == BottomTab::Messages {
                    r.on_hover_text(self.messages_counts_text())
                } else {
                    r
                };
                if r.clicked() {
                    self.bottom = tab;
                }
            }
        });
        ui.add_space(theme::space::XS);
        match self.bottom {
            BottomTab::Verify => {
                egui::ScrollArea::vertical()
                    .id_salt("verify_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.verify_ui(ui));
            }
            BottomTab::Gcode => self.gcode_ui(ui),
            BottomTab::Commands => self.commands_ui(ui),
            BottomTab::Messages => self.messages_ui(ui),
        }
    }

    /// The findings of the selected setup's last calculation, while it is current.
    pub fn verify_report(&self) -> Option<&crate::findings::VerifyReport> {
        let setup = self.setup.as_deref()?;
        if !self.calc_current(setup) {
            return None;
        }
        self.ws.calcs.get(setup).map(|c| &c.report)
    }

    /// Acknowledges warning `index` of the selected setup's findings. Returns whether it was an
    /// open warning. Acknowledged warnings stay listed.
    pub fn acknowledge(&mut self, index: usize) -> bool {
        let Some(setup) = self.setup.clone() else {
            return false;
        };
        if !self.calc_current(&setup) {
            return false;
        }
        self.ws
            .calcs
            .get_mut(&setup)
            .is_some_and(|c| c.report.acknowledge(index))
    }

    /// Click-to-locate: finding `index` of the selected setup. Selects its operation, centres
    /// the 3D view on its point and makes its line the G-code tab's current line (switching to
    /// that tab when the line is all there is). Returns whether anything was located.
    pub fn locate(&mut self, index: usize) -> bool {
        let Some(setup) = self.setup.clone() else {
            return false;
        };
        let Some(f) = self
            .verify_report()
            .and_then(|r| r.findings.get(index))
            .cloned()
        else {
            return false;
        };
        let mut found = false;
        if let Some(op) = &f.op
            && self.ws.job.as_ref().and_then(|j| j.find_op(op)).is_some()
        {
            self.ws.selection = Selection::Op(op.clone());
            self.left = crate::LeftTab::GeometryOps;
            found = true;
        }
        if let Some(p) = f.point {
            // The point is in the setup's workpiece frame, the frame the view shows the setup in.
            if self.view_stale || self.view_setup.as_deref() != Some(setup.as_str()) {
                self.refresh_view();
            }
            found |= self.view.look_at(p);
        }
        if let Some(g) = f.gcode
            && g.file < self.program_files(&setup).len()
        {
            self.set_gcode_line(g.file, g.line);
            if f.op.is_none() && f.point.is_none() {
                self.bottom = BottomTab::Gcode;
            }
            found = true;
        }
        found
    }

    /// The posted programs of a setup's last calculation that passed: (T number, text).
    pub fn program_files(&self, setup: &str) -> Vec<(u64, &str)> {
        let Some(Ok(v)) = self.calculation(setup) else {
            return Vec::new();
        };
        v["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .filter_map(|f| Some((f["tool"].as_u64()?, f["text"].as_str()?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Makes `line` (1-based) of file `file` the G-code tab's current line and scrolls to it
    /// when the tab is next drawn. Playback (M2.6) calls this to keep the text in step.
    pub fn set_gcode_line(&mut self, file: usize, line: usize) {
        self.panel.gcode_file = file;
        self.panel.current_line = Some(line);
        self.panel.scroll_to_line = true;
    }

    /// The G-code tab's file and current line.
    pub fn gcode_line(&self) -> (usize, Option<usize>) {
        (self.panel.gcode_file, self.panel.current_line)
    }

    fn verify_ui(&mut self, ui: &mut Ui) {
        let Some(setup) = self.setup.clone() else {
            ui.weak("No verification yet: open a job with a setup and Calculate it");
            return;
        };
        let Some(calc) = self.ws.calcs.get(&setup) else {
            ui.weak(format!(
                "Setup {setup} is not calculated yet: Calculate generates, posts and verifies it"
            ));
            return;
        };
        if !self.calc_current(&setup) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "The job changed since setup {setup} was calculated: the {} findings of that \
                     calculation no longer apply. Calculate to verify it again.",
                    calc.report.findings.len()
                ),
            );
            return;
        }
        let r = &calc.report;
        let verdict = match (&calc.outcome, r.pass) {
            (Ok(_), _) => "passed".to_owned(),
            (Err(_), Some(false)) => "failed".to_owned(),
            (Err((code, _)), _) => format!("not verified ({code})"),
        };
        let mut head = format!("Verification of setup {setup}: {verdict}");
        if let Some(c) = r.coverage_pct {
            head.push_str(&format!(" · coverage {c:.1} %"));
        }
        let warnings = r.count(Level::Warning);
        head.push_str(&format!(
            " · {} blocking, {warnings} warnings ({} acknowledged), {} info",
            r.count(Level::Block),
            warnings.saturating_sub(r.open_warnings()),
            r.count(Level::Info),
        ));
        let verdict_severity = match (&calc.outcome, r.count(Level::Block)) {
            (Ok(_), 0) => theme::Severity::Ok,
            _ => theme::Severity::Error,
        };
        theme::status(ui, verdict_severity, head);
        for (code, total) in &r.unlisted {
            ui.weak(format!(
                "{code}: {total} findings in all; the report lists the worst of them"
            ));
        }
        let findings: Vec<(usize, Finding, bool)> = r
            .findings
            .iter()
            .enumerate()
            .map(|(i, f)| (i, f.clone(), r.acknowledged.contains(&i)))
            .collect();
        let mut locate = None;
        let mut ack = None;
        for level in Level::ALL {
            let group: Vec<&(usize, Finding, bool)> = findings
                .iter()
                .filter(|(_, f, _)| f.level == level)
                .collect();
            if group.is_empty() {
                continue;
            }
            let color = match level {
                Level::Block => ui.visuals().error_fg_color,
                Level::Warning => ui.visuals().warn_fg_color,
                Level::Info => ui.visuals().text_color(),
            };
            let mut rows = |ui: &mut Ui| {
                for (i, f, acked) in &group {
                    ui.horizontal(|ui| {
                        let locate_button = ActionButton::new("Locate").icon(Icon::Locate).small();
                        if ui
                            .add_enabled(f.locatable(), locate_button)
                            .on_hover_text(
                                "Select its operation, centre the 3D view on its point, show \
                                 its G-code line",
                            )
                            .clicked()
                        {
                            locate = Some(*i);
                        }
                        if f.level == Level::Warning {
                            if *acked {
                                ui.weak("acknowledged");
                            } else if ui.add(ActionButton::new("Acknowledge").small()).clicked() {
                                ack = Some(*i);
                            }
                        }
                        let c = if *acked {
                            ui.visuals().weak_text_color()
                        } else {
                            color
                        };
                        let r = ui.colored_label(c, f.text());
                        // The code's plain-language explanation (the Messages tab's table).
                        if let Some(x) = crate::messages::explanation(&f.code) {
                            r.on_hover_text(format!(
                                "{}. {} What to do: {}",
                                x.title, x.meaning, x.action
                            ));
                        }
                    });
                }
            };
            let heading = format!("{} ({})", level.heading(), group.len());
            if level == Level::Info {
                egui::CollapsingHeader::new(heading)
                    .id_salt("verify_info")
                    .show(ui, rows);
            } else {
                let icon = match level {
                    Level::Block => Icon::Error,
                    _ => Icon::Warning,
                };
                theme::icon_text(ui, icon, color, heading);
                rows(ui);
            }
        }
        if findings.is_empty() {
            ui.label("No findings");
        }
        if let Some(i) = ack {
            self.acknowledge(i);
        }
        if let Some(i) = locate {
            self.locate(i);
        }
    }

    fn gcode_ui(&mut self, ui: &mut Ui) {
        let Some(setup) = self.setup.clone() else {
            ui.weak("No program yet: open a job with a setup and Calculate it");
            return;
        };
        let stale = !self.calc_current(&setup);
        // Borrow the calculation and the panel's state apart, so the text is never copied.
        let panel = &mut self.panel;
        let v = match self.ws.calcs.get(&setup).map(|c| &c.outcome) {
            None => {
                ui.weak(format!("No program yet: setup {setup} is not calculated"));
                return;
            }
            Some(Err((code, _))) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!(
                        "No program: the last calculation of setup {setup} failed ({code}). \
                         Only programs the oracle passed are shown or written; the Verify tab \
                         has its findings."
                    ),
                );
                return;
            }
            Some(Ok(v)) => v,
        };
        if stale {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The job changed since this program was calculated: Calculate again before \
                 using it",
            );
        }
        // (T number, text, sha256, line count) of each file.
        let files: Vec<(u64, &str, &str, u64)> = v["files"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|f| {
                        Some((
                            f["tool"].as_u64()?,
                            f["text"].as_str()?,
                            f["sha256"].as_str().unwrap_or_default(),
                            f["lines"].as_u64().unwrap_or(0),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if files.is_empty() {
            ui.weak("The calculation returned no program text");
            return;
        }
        if panel.gcode_file >= files.len() {
            panel.gcode_file = 0;
            panel.current_line = None;
        }
        ui.horizontal(|ui| {
            for (i, (tool, _, _, lines)) in files.iter().enumerate() {
                let label = format!("T{tool} ({lines} lines)");
                if ui.selectable_label(panel.gcode_file == i, label).clicked()
                    && panel.gcode_file != i
                {
                    panel.gcode_file = i;
                    panel.current_line = None;
                }
            }
            if let Some(l) = panel.current_line {
                ui.separator();
                ui.label(format!("Current line: {l}"));
            }
        });
        let file = panel.gcode_file;
        let Some(&(_, text, sha, _)) = files.get(file) else {
            return;
        };
        let key = format!("{setup}\n{file}\n{sha}");
        if panel.lines.as_ref().is_none_or(|(k, _)| *k != key) {
            panel.lines = Some((key, line_ranges(text)));
        }
        let ranges: &[(usize, usize)] = panel.lines.as_ref().map_or(&[], |(_, r)| r);
        let n = ranges.len();
        let width = n.to_string().len();
        // Compact rows: a line is a button no taller than its text.
        let sp = ui.spacing_mut();
        sp.item_spacing.y = 1.0;
        sp.button_padding.y = 2.0;
        sp.interact_size.y = 16.0;
        // One point more than a framed row (selected or hovered) takes, rounded up.
        let row = (ui.text_style_height(&egui::TextStyle::Monospace).max(1.0)
            + ui.spacing().button_padding.y * 2.0
            + 1.0)
            .ceil()
            .max(ui.spacing().interact_size.y);
        let mut area = egui::ScrollArea::both()
            .id_salt("gcode_scroll")
            .auto_shrink([false, false]);
        if panel.scroll_to_line
            && let Some(l) = panel.current_line
        {
            // A line past the end (playback may run ahead of a file) scrolls to the end; the
            // offset never exceeds the text, so egui's row arithmetic cannot overflow.
            let step = row + ui.spacing().item_spacing.y;
            // The line about the middle of the view, the view never past the last line (egui
            // clamps an offset beyond the end only once the pointer is over it, which moves
            // the rows under the pointer).
            let view = ui.available_height().max(step);
            let visible = (view / step) as usize;
            let to = l.min(n).saturating_sub(visible / 2 + 1);
            let end = (n as f32 * step - view).max(0.0);
            area = area.vertical_scroll_offset((to as f32 * step).min(end));
            panel.scroll_to_line = false;
        }
        let current = panel.current_line;
        let mut clicked = None;
        area.show_rows(ui, row, n, |ui, rows| {
            for i in rows {
                let Some(&(a, b)) = ranges.get(i) else {
                    continue;
                };
                let body = text.get(a..b).unwrap_or_default();
                let number = i + 1;
                let line = egui::RichText::new(format!("{number:>width$}  {body}")).monospace();
                if ui
                    .add(
                        // Every row exactly `row` high, framed or not, so that the rows sit
                        // where `show_rows` expects them.
                        egui::Button::selectable(current == Some(number), line)
                            .truncate()
                            .min_size(egui::vec2(0.0, row)),
                    )
                    .clicked()
                {
                    clicked = Some(number);
                }
            }
        });
        if let Some(l) = clicked {
            panel.current_line = Some(l);
        }
    }

    fn commands_ui(&mut self, ui: &mut Ui) {
        let mut copy = None;
        ui.horizontal(|ui| {
            if let Some(n) = self.command_count {
                ui.weak(format!("{n} registry commands available"));
            }
            let copy_all = ActionButton::new("Copy all").icon(Icon::Copy).small();
            if ui
                .add_enabled(!self.log.is_empty(), copy_all)
                .on_hover_text("Every command as a CLI call, one per line")
                .clicked()
            {
                let all: Vec<String> = self.log.iter().map(CommandRecord::cli_line).collect();
                copy = Some(all.join("\n"));
            }
            if let Some(c) = &self.panel.copied {
                let first = c.lines().next().unwrap_or_default();
                let more = if c.lines().count() > 1 { " …" } else { "" };
                ui.weak(format!("Copied: {first}{more}"));
            }
        });
        let row = ui.text_style_height(&egui::TextStyle::Monospace).max(1.0)
            + ui.spacing().button_padding.y * 2.0;
        egui::ScrollArea::vertical()
            .id_salt("commands_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row, self.log.len(), |ui, rows| {
                for i in rows {
                    let Some(r) = self.log.get(i) else { continue };
                    let line = r.cli_line();
                    ui.horizontal(|ui| {
                        if ui
                            .add(ActionButton::new("Copy").icon(Icon::Copy).small())
                            .on_hover_text("Copy the CLI call")
                            .clicked()
                        {
                            copy = Some(line.clone());
                        }
                        if ui
                            .add(ActionButton::new("Copy MCP").small())
                            .on_hover_text("Copy the MCP tools/call params")
                            .clicked()
                        {
                            copy = Some(r.mcp_call());
                        }
                        if let Some((code, message)) = &r.error {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                format!("{code}: {message}"),
                            );
                        }
                        ui.add(egui::Label::new(egui::RichText::new(&line).monospace()).truncate());
                    });
                }
            });
        if let Some(text) = copy {
            ui.ctx().copy_text(text.clone());
            self.panel.copied = Some(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_without_their_ends() {
        let t = "G21\r\nG90\n\nM2";
        let r = line_ranges(t);
        let lines: Vec<&str> = r.iter().map(|&(a, b)| &t[a..b]).collect();
        assert_eq!(lines, ["G21", "G90", "", "M2"]);
        assert!(line_ranges("").is_empty());
    }

    #[test]
    fn the_mcp_call_names_the_tool() {
        let r = CommandRecord {
            id: "job.run".into(),
            params: serde_json::json!({ "session": true }),
            error: None,
        };
        assert_eq!(
            r.mcp_call(),
            r#"{"name":"job_run","arguments":{"session":true}}"#
        );
    }
}
