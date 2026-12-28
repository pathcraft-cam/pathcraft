//! The bottom panel (architecture §9.1, D42, M2.5), always visible, four tabs:
//!
//! * **Verify**: the verdict on the selected setup's last calculation in words and colour,
//!   and its findings grouped by severity, operation and kind, each kind with what it means for
//!   the part, each finding with where it points, its numbers at 0.01 ([`crate::findings`],
//!   M2b.12); *Locate* selects its operation, centres the 3D view on its point, opens playback
//!   paused at its step (M2b.13) and puts its G-code line in the G-code tab. Below the counts,
//!   the program's estimated cycle time (`job.run`'s `cycle_time`, M4.10), per operation in its
//!   tooltip. Warnings stay listed until the job changes; *Acknowledge*
//!   marks them, it never hides them.
//! * **G-code**: the posted programs of the selected setup's last calculation (a file per tool
//!   change), read-only, with the current line highlighted ([`Shell::set_gcode_line`], the hook
//!   playback uses, M2.6). Each file's tab has the name `job.run` gives it ([`file_label`]):
//!   `T1`, `T2`, or `1.T1`, `2.T2`, `3.T1` when a tool comes back.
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
use crate::findings::Group;
use crate::findings::Level;
use crate::findings::VerifyReport;
use crate::findings::count_of;
use crate::findings::part_effect;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;

/// Under the Verify tab's engagement lines (M2m.2): the oracle measures the engagement on the
/// cutter's cylindrical flank, so a ball's (and a bull-nose's) counts above its equator (its
/// corner) only.
pub(crate) const ENGAGEMENT_NOTE: &str = "Measured on the cutter's straight side: a ball end \
     mill's engagement counts above its equator only, a bull-nose's above its corner radius";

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
    /// Where the program goes (the path *Export G-code…*'s dialog picked), and what the last
    /// export did, which the export toast and the Messages tab say (D62).
    pub export_path: String,
    pub last_export: Option<Result<String, String>>,
}

/// The name of file `i` (0-based) of a `job.run` result, `files[i]`: its `name`, the engine's
/// one rule for naming a program's files (`T1`, `T2`; `1.T1`, `2.T2`, `3.T1` when a tool comes
/// back), which its written path and the oracle's report use too. A file without one is "file"
/// and its place, never a name made up here.
pub(crate) fn file_label(f: &serde_json::Value, i: usize) -> String {
    match f["name"].as_str() {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => format!("file {}", i.saturating_add(1)),
    }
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

/// The oracle's code of a gouge (oracle.md): material cut where the part stands.
const GOUGE: &str = "gouge";

/// The Verify tab's button that judges a setup against its drawing in place of its fixed model
/// (M2l.13).
pub const JUDGE_AGAINST_DRAWING: &str = "Judge against the drawing";

/// What the Verify tab says of a setup judged against the fixed model `part` that fails with
/// gouges (M2l.13).
fn fixed_model_words(part: &str) -> String {
    format!(
        "This setup is judged against the fixed model `{part}` (its model to verify against), \
         which may not match the edited operations: a tab or a hole changed since the model was \
         made shows as a gouge. Judge against the drawing to verify the program against a part \
         derived from the drawing and the operations."
    )
}

impl Shell {
    pub(crate) fn bottom_ui(&mut self, ui: &mut Ui) {
        // The panel keeps the height it was given whatever the tab shows: a short tab ("No
        // program yet") would otherwise shrink it to its content.
        ui.set_min_height(ui.available_height());
        // The tabs, with the button that collapses the panel to them (M2b.9).
        self.bottom_tabs(ui);
        ui.add_space(theme::space::XS);
        // One line high (M2l.2): the tab's line, without the scrolled area under it, which
        // would need more height.
        if self.panes.bottom_line {
            match self.bottom {
                BottomTab::Verify => self.verify_ui(ui),
                BottomTab::Gcode => self.gcode_ui(ui),
                BottomTab::Messages | BottomTab::Commands => {
                    theme::hint(ui, crate::messages::NO_MESSAGES);
                }
            }
            return;
        }
        // Locating a finding or a message waits while a long command runs (M2e.8); the
        // G-code and the Commands run nothing.
        match self.bottom {
            BottomTab::Verify => self.busy_region(ui, |shell, ui| {
                egui::ScrollArea::vertical()
                    .id_salt("verify_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| shell.verify_ui(ui));
            }),
            BottomTab::Gcode => self.gcode_ui(ui),
            BottomTab::Commands => self.commands_ui(ui),
            BottomTab::Messages => self.busy_region(ui, |shell, ui| shell.messages_ui(ui)),
        }
    }

    /// Whether the open bottom panel is one line high, its tab row and a line (M2l.2): until
    /// the selected setup has a current verification it is as high as the shown tab's
    /// content, one line where that is a line (Verify: "No verification yet"; G-code: "No
    /// program yet"; Messages: its counts, with no message), and the inspector and the 3D view
    /// keep the rest. The list of Commands, messages, and a verification get the panel's full
    /// height, which it then keeps on every tab (the owner's UI review).
    pub fn bottom_one_line(&self) -> bool {
        if self.verify_report().is_some() {
            return false;
        }
        match self.bottom {
            BottomTab::Verify => true,
            BottomTab::Gcode => !self
                .setup
                .as_deref()
                .and_then(|s| self.ws.calcs.get(s))
                .is_some_and(|c| c.outcome.is_ok()),
            BottomTab::Messages => self.msgs.current().is_empty() && self.msgs.earlier().is_empty(),
            BottomTab::Commands => false,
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
    /// the 3D view on its point, opens playback paused at its step for an oracle finding
    /// (M2b.13) and makes its line the G-code tab's current line (switching to that tab when
    /// the line is all there is). Returns whether anything was located.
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
            self.select(Selection::Op(op.clone()));
            found = true;
        }
        if let Some(p) = f.point {
            // The point is in the setup's workpiece frame, the frame the view shows the setup in.
            if self.view_stale || self.view_setup.as_deref() != Some(setup.as_str()) {
                self.refresh_view();
            }
            found |= self.view.look_at(p);
        }
        // Playback paused at the finding's step, with the tool shown (M2b.13).
        found |= self.play_to_finding(&f);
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

    /// The names of the posted programs of [`Shell::program_files`], in the same order: as
    /// `job.run` names them and writes their paths ([`file_label`]).
    pub fn program_file_names(&self, setup: &str) -> Vec<String> {
        let Some(Ok(v)) = self.calculation(setup) else {
            return Vec::new();
        };
        v["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f["tool"].is_u64() && f["text"].is_string())
                    .map(|(i, f)| file_label(f, i))
                    .collect()
            })
            .unwrap_or_default()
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
            ui.weak(
                "No verification yet: choose the stock and origin, add an operation and Calculate",
            );
            return;
        };
        // The setup is named once there are two (M2c.10).
        let quiet = self.quiet_setup();
        let Some(calc) = self.ws.calcs.get(&setup) else {
            ui.weak(if quiet {
                "The program is not calculated yet: Calculate generates, posts and verifies it"
                    .to_owned()
            } else {
                format!(
                    "Setup {setup} is not calculated yet: Calculate generates, posts and verifies \
                     it"
                )
            });
            return;
        };
        if !self.calc_current(&setup) {
            let since = if quiet {
                "the program".to_owned()
            } else {
                format!("setup {setup}")
            };
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "The job changed since {since} was calculated: the {} findings of that \
                     calculation no longer apply. Calculate to verify it again.",
                    calc.report.findings.len()
                ),
            );
            return;
        }
        let r = &calc.report;
        // The verdict in words and its colour (D57): never a clean pass while warnings stand.
        let verdict = calc.verdict();
        theme::status(
            ui,
            verdict.severity(),
            if quiet {
                format!("Verification: {}", verdict.words())
            } else {
                format!("Verification of setup {setup}: {}", verdict.words())
            },
        );
        // The counts are the report's: every finding, listed or not.
        let mut counts = Vec::new();
        if let Some(c) = r.coverage_pct {
            counts.push(format!("Coverage {c:.1} %"));
        }
        counts.push(format!("{} blocking", r.total(Level::Block)));
        let warnings = r.total(Level::Warning);
        let acknowledged = r.count(Level::Warning).saturating_sub(r.open_warnings());
        counts.push(if acknowledged > 0 {
            format!(
                "{} ({acknowledged} acknowledged)",
                count_of(warnings, "warning")
            )
        } else {
            count_of(warnings, "warning")
        });
        counts.push(format!("{} info", r.total(Level::Info)));
        theme::hint(ui, counts.join(" · "));
        // A setup judged against a fixed model that fails with gouges (M2l.13): the model may
        // not match the edited operations (a tab added, a hole moved); offer the drawing.
        let mut judge_drawing = None;
        if r.findings.iter().any(|f| f.oracle && f.code == GOUGE)
            && let Some((index, part)) = self.fixed_model(&setup)
        {
            theme::status(ui, theme::Severity::Warning, fixed_model_words(&part));
            if ui
                .add(ActionButton::new(JUDGE_AGAINST_DRAWING))
                .on_hover_text(
                    "Removes the setup's model to verify against, so the next Calculate judges \
                     the program against a part derived from the drawing and the operations",
                )
                .clicked()
            {
                judge_drawing = Some((index, part));
            }
        }
        // The cycle-time estimate beside the report (M4.10), its split by operation in the
        // tooltip.
        if let Ok(v) = &calc.outcome
            && let Some(words) = crate::findings::cycle_time_words(&v["cycle_time"])
        {
            theme::hint(ui, words).on_hover_text(crate::findings::cycle_time_details(
                &v["cycle_time"],
                &r.ops,
            ));
        }
        // The oracle's radial engagement per operation (M4.1), one line each.
        if !r.engagement.is_empty() {
            egui::CollapsingHeader::new("Largest radial engagement per operation")
                .id_salt("verify_engagement")
                .default_open(true)
                .show(ui, |ui| {
                    // Where the oracle reads it (oracle.md §2 step 3c, M2m.2).
                    theme::hint(ui, ENGAGEMENT_NOTE);
                    for e in &r.engagement {
                        theme::hint(ui, r.engagement_words(e));
                    }
                });
        }
        let groups = r.groups();
        let mut locate = None;
        let mut ack = None;
        for level in Level::ALL {
            let in_level: Vec<&Group> = groups.iter().filter(|g| g.level == level).collect();
            if in_level.is_empty() {
                continue;
            }
            let color = match level {
                Level::Block => theme::color::ERROR,
                Level::Warning => theme::color::WARNING,
                Level::Info => theme::color::TEXT,
            };
            let mut show = |ui: &mut Ui| {
                for g in &in_level {
                    group_ui(ui, r, g, color, &mut locate, &mut ack);
                }
            };
            let heading = format!("{} ({})", level.heading(), r.total(level));
            if level == Level::Info {
                egui::CollapsingHeader::new(heading)
                    .id_salt("verify_info")
                    .show(ui, show);
            } else {
                let icon = match level {
                    Level::Block => Icon::Error,
                    _ => Icon::Warning,
                };
                theme::icon_text(ui, icon, color, heading);
                show(ui);
            }
        }
        if groups.is_empty() {
            ui.label("No findings");
        }
        if let Some(i) = ack {
            self.acknowledge(i);
        }
        if let Some(i) = locate {
            self.locate(i);
        }
        if let Some((index, part)) = judge_drawing {
            self.edit(
                "job.edit",
                serde_json::json!({
                    "patch": [{ "op": "remove", "path": format!("/setups/{index}/verify_part") }],
                    "summary": format!("verify setup {setup} against its drawing, not `{part}`"),
                }),
            );
        }
    }

    /// The index of setup `setup` and its `verify_part` where the setup has one and the parts
    /// its operations name are all drawings, so a part could be derived from the drawing and the
    /// operations instead (architecture §3, "What a 2D job is verified against").
    fn fixed_model(&self, setup: &str) -> Option<(usize, String)> {
        let job = &self.ws.job.as_ref()?.job;
        let setups = job["setups"].as_array()?;
        let index = setups.iter().position(|s| s["id"] == setup)?;
        let s = setups.get(index)?;
        let part = s["verify_part"].as_str()?.to_owned();
        let parts = job["parts"].as_array()?;
        let is_drawing = |id: &str| {
            parts.iter().any(|p| {
                p["id"] == id
                    && p["source"]["format"]
                        .as_str()
                        .is_some_and(|f| matches!(f, "dxf" | "svg"))
            })
        };
        // An operation's part as the job reads it (`Job::operation_part`): its own, or the
        // job's only part.
        let op_part = |o: &serde_json::Value| -> Option<String> {
            match (o["geometry"]["part"].as_str(), parts.as_slice()) {
                (Some(id), _) => Some(id.to_owned()),
                (None, [only]) => only["id"].as_str().map(str::to_owned),
                _ => None,
            }
        };
        // As the engine derives one: the parts the operations name (a facing names none) are
        // all drawings.
        let ids: Vec<String> = s["operations"]
            .as_array()?
            .iter()
            .filter_map(op_part)
            .collect();
        let drawings = !ids.is_empty() && ids.iter().all(|id| is_drawing(id));
        drawings.then_some((index, part))
    }

    fn gcode_ui(&mut self, ui: &mut Ui) {
        let Some(setup) = self.setup.clone() else {
            ui.weak("No program yet: open a job with a setup and Calculate it");
            return;
        };
        let stale = !self.calc_current(&setup);
        // The setup is named once there are two (M2c.10).
        let of = if self.quiet_setup() {
            String::new()
        } else {
            format!(" of setup {setup}")
        };
        // Borrow the calculation and the panel's state apart, so the text is never copied.
        let panel = &mut self.panel;
        let v = match self.ws.calcs.get(&setup).map(|c| &c.outcome) {
            None => {
                ui.weak(if of.is_empty() {
                    "No program yet: it is not calculated".to_owned()
                } else {
                    format!("No program yet: setup {setup} is not calculated")
                });
                return;
            }
            Some(Err((code, _))) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!(
                        "No program: the last calculation{of} failed ({code}). \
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
        // (name, text, sha256, line count) of each file.
        let files: Vec<(String, &str, &str, u64)> = v["files"]
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .filter_map(|(i, f)| {
                        f["tool"].as_u64()?;
                        Some((
                            file_label(f, i),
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
            for (i, (name, _, _, lines)) in files.iter().enumerate() {
                let label = format!("{name} ({lines} lines)");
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
        let row = commands_row_height(ui);
        egui::ScrollArea::vertical()
            .id_salt("commands_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row, self.log.len(), |ui, rows| {
                for i in rows {
                    let Some(r) = self.log.get(i) else { continue };
                    let line = r.cli_line();
                    ui.horizontal(|ui| {
                        // Exactly the height `show_rows` lays the rows out by.
                        ui.set_min_height(row);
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
                        // A run of calls made each frame (playback's stock): how many.
                        if r.count > 1 {
                            ui.weak(format!("×{}", r.count)).on_hover_text(format!(
                                "{} calls one after another; the line is the last, which gives the same result alone",
                                r.count
                            ));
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

/// One group of the Verify tab: its kind and operation with the count (listed or not), the
/// kind's sentence on what it means for the part, its findings worst first, each with *Locate*
/// and (a warning) *Acknowledge*, and how many more the report counts without listing them.
/// An acknowledged warning stays listed, dimmed.
fn group_ui(
    ui: &mut Ui,
    r: &VerifyReport,
    g: &Group,
    color: egui::Color32,
    locate: &mut Option<usize>,
    ack: &mut Option<usize>,
) {
    let heading = r.group_heading(g);
    let op_salt = g.op.clone().unwrap_or_default();
    egui::CollapsingHeader::new(egui::RichText::new(heading).color(color))
        .id_salt(("verify_group", g.level, op_salt, g.code.as_str()))
        .default_open(true)
        .show(ui, |ui| {
            if let Some(s) = part_effect(&g.code) {
                theme::hint(ui, s);
            }
            for &i in &g.listed {
                let Some(f) = r.findings.get(i) else {
                    continue;
                };
                let acked = r.acknowledged.contains(&i);
                ui.horizontal(|ui| {
                    let locate_button = ActionButton::new("Locate").icon(Icon::Locate).small();
                    if ui
                        .add_enabled(f.locatable(), locate_button)
                        .on_hover_text(
                            "Select its operation, centre the 3D view on its point, show its \
                             G-code line",
                        )
                        .clicked()
                    {
                        *locate = Some(i);
                    }
                    if f.level == Level::Warning {
                        if acked {
                            ui.weak("acknowledged");
                        } else if ui.add(ActionButton::new("Acknowledge").small()).clicked() {
                            *ack = Some(i);
                        }
                    }
                    let c = if acked {
                        ui.visuals().weak_text_color()
                    } else {
                        color
                    };
                    // Numbers at 0.01; the finding as reported, and its code's explanation, in
                    // the tooltip.
                    let mut tip = f.text();
                    if let Some(x) = crate::messages::explanation(&f.code) {
                        tip.push_str(&format!(
                            "\n\n{}. {} What to do: {}",
                            x.title, x.meaning, x.action
                        ));
                    }
                    ui.colored_label(c, f.display_in(crate::units::of(ui.ctx())))
                        .on_hover_text(tip);
                });
            }
            if g.unlisted > 0 {
                ui.weak(format!(
                    "{} more counted but not listed: the report lists only the worst of each kind",
                    g.unlisted
                ));
            }
        });
}

/// The height of a row of the Commands tab: the tallest of what a row holds (the least height of
/// a horizontal row, the small buttons, the monospace command line, an error's text).
/// `ScrollArea::show_rows` lays the rows out by this height, so a row must be exactly this
/// high: a row taller than it makes the content's height change from frame to frame at the
/// end of the list, and with `stick_to_bottom` the rows jitter.
pub(crate) fn commands_row_height(ui: &Ui) -> f32 {
    ui.spacing()
        .interact_size
        .y
        .max(crate::theme::size::SMALL_BUTTON)
        .max(ui.text_style_height(&egui::TextStyle::Monospace))
        .max(ui.text_style_height(&egui::TextStyle::Body))
        .max(1.0)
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
            count: 1,
        };
        assert_eq!(
            r.mcp_call(),
            r#"{"name":"job_run","arguments":{"session":true}}"#
        );
    }
}
