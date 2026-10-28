//! egui desktop UI front end: the shell of architecture §9.1 (D42).
//!
//! The shell draws the layout (ribbon with its always-visible strip, left panel, 3D view,
//! inspector, bottom panel, status bar) and runs every action as a registry command through a
//! [`Dispatch`] the front end supplies: the desktop app wraps `Registry::invoke` in its
//! last-resort panic guard (§13), a test uses the bare registry ([`harness`]). The shell holds no
//! CAM logic; each command it runs is logged as that command, copyable for the CLI or MCP.
//!
//! Fonts: egui's bundled fonts, with fonts the front end supplies in front of them ([`fonts`];
//! AGENTS.md rule 8, D45).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// The engine's CommandError carries every diagnostic; errors are the cold path.
#![allow(clippy::result_large_err)]

pub mod fonts;
#[cfg(any(test, feature = "harness"))]
pub mod harness;
pub mod view3d;

pub use egui;

use egui::Ui;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;

/// Runs registry commands for the shell. Every UI action goes through here, so the UI has no
/// path to the engine that the CLI and MCP lack (§9).
pub trait Dispatch {
    /// `Registry::invoke`: `{ "value", "diagnostics" }` or the command's error.
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError>;
}

/// The ribbon tabs (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RibbonTab {
    Job,
    Geometry,
    Toolpaths,
    Simulation,
    Export,
}

impl RibbonTab {
    pub const ALL: [RibbonTab; 5] = [
        RibbonTab::Job,
        RibbonTab::Geometry,
        RibbonTab::Toolpaths,
        RibbonTab::Simulation,
        RibbonTab::Export,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RibbonTab::Job => "Job",
            RibbonTab::Geometry => "Geometry",
            RibbonTab::Toolpaths => "Toolpaths",
            RibbonTab::Simulation => "Simulation",
            RibbonTab::Export => "Export",
        }
    }

    /// What the tab will hold; shown until its package fills it.
    fn placeholder(self) -> &'static str {
        match self {
            RibbonTab::Job => "File, setups, tool and machine libraries (M2.3)",
            RibbonTab::Geometry => "Import, move, rotate, scale, mirror (M2.3)",
            RibbonTab::Toolpaths => "Operations by kind and their order (M2.3)",
            RibbonTab::Simulation => "Playback and the verify report (M2.5, M2.6)",
            RibbonTab::Export => "G-code export and verifying a foreign file (M2.5)",
        }
    }
}

/// The left panel's tabs; one is visible at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Setup,
    GeometryOps,
}

impl LeftTab {
    pub const ALL: [LeftTab; 2] = [LeftTab::Setup, LeftTab::GeometryOps];

    pub fn label(self) -> &'static str {
        match self {
            LeftTab::Setup => "Setup",
            LeftTab::GeometryOps => "Geometry & operations",
        }
    }
}

/// The bottom panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Verify,
    Gcode,
    Commands,
}

impl BottomTab {
    pub const ALL: [BottomTab; 3] = [BottomTab::Verify, BottomTab::Gcode, BottomTab::Commands];

    pub fn label(self) -> &'static str {
        match self {
            BottomTab::Verify => "Verify",
            BottomTab::Gcode => "G-code",
            BottomTab::Commands => "Commands",
        }
    }
}

/// One command the shell ran, as the Commands tab shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandRecord {
    pub id: String,
    pub params: Value,
    /// `None` on success, else the error code and message.
    pub error: Option<(String, String)>,
}

impl CommandRecord {
    /// The same command for the CLI: `pathcraft-cli call <id> '<params>'` (POSIX quoting).
    pub fn cli_line(&self) -> String {
        let params = serde_json::to_string(&self.params).unwrap_or_else(|_| "{}".to_owned());
        format!(
            "pathcraft-cli call {} '{}'",
            self.id,
            params.replace('\'', r"'\''")
        )
    }
}

/// The desktop UI's state and layout.
pub struct Shell {
    dispatch: Box<dyn Dispatch>,
    ribbon: RibbonTab,
    left: LeftTab,
    bottom: BottomTab,
    /// The setups of the open job and the selected one (filled from M2.3 on).
    setups: Vec<String>,
    setup: Option<String>,
    log: Vec<CommandRecord>,
    /// Problems found while starting (machine library, fonts); shown in the Verify tab, never
    /// dropped.
    notices: Vec<String>,
    /// Registry commands available, from `command.list` on the first frame.
    command_count: Option<usize>,
    started: bool,
    /// The 3D view (M2.4); its data comes from `view.scene`.
    view: view3d::View3d,
}

impl Shell {
    pub fn new(dispatch: Box<dyn Dispatch>) -> Self {
        Shell {
            dispatch,
            ribbon: RibbonTab::Job,
            left: LeftTab::Setup,
            bottom: BottomTab::Verify,
            setups: Vec::new(),
            setup: None,
            log: Vec::new(),
            notices: Vec::new(),
            command_count: None,
            started: false,
            view: view3d::View3d::new(),
        }
    }

    /// The front end installed the 3D view's GPU renderer (`view3d::gpu::install`).
    pub fn with_gpu_view(mut self) -> Self {
        self.view.set_gpu(true);
        self
    }

    pub fn view(&self) -> &view3d::View3d {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut view3d::View3d {
        &mut self.view
    }

    /// Reloads the 3D view from the open job (`view.scene` with `session: true`, for the
    /// selected setup). Call it after anything that changes what the view shows: opening a
    /// job, an edit, a Calculate.
    pub fn refresh_view(&mut self) {
        let mut params = json!({ "session": true });
        if let Some(s) = &self.setup {
            params["setup"] = json!(s);
        }
        let result = self.call("view.scene", params);
        self.view.load(result);
    }

    /// Adds problems found while starting; they stay visible in the Verify tab.
    pub fn with_notices(mut self, notices: Vec<String>) -> Self {
        self.notices.extend(notices);
        self
    }

    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// Every command run so far, oldest first.
    pub fn log(&self) -> &[CommandRecord] {
        &self.log
    }

    pub fn ribbon_tab(&self) -> RibbonTab {
        self.ribbon
    }

    pub fn left_tab(&self) -> LeftTab {
        self.left
    }

    pub fn bottom_tab(&self) -> BottomTab {
        self.bottom
    }

    pub fn command_count(&self) -> Option<usize> {
        self.command_count
    }

    /// Runs registry command `id` and records it in the Commands tab.
    pub fn call(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        let result = self.dispatch.invoke(id, params.clone());
        self.log.push(CommandRecord {
            id: id.to_owned(),
            params,
            error: result
                .as_ref()
                .err()
                .map(|e| (e.code.clone(), e.message.clone())),
        });
        result
    }

    /// First frame: ask the registry what it offers, through the same path as every action.
    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        match self.call("command.list", json!({})) {
            Ok(v) => {
                self.command_count = v["value"].as_array().map(Vec::len);
                if self.command_count.is_none() {
                    self.notices
                        .push("command.list returned no command list".to_owned());
                }
            }
            Err(e) => self
                .notices
                .push(format!("command.list failed: {}: {}", e.code, e.message)),
        }
    }

    /// Draws the whole window into `ui` (the root `Ui` of the frame).
    pub fn ui(&mut self, ui: &mut Ui) {
        self.start();
        egui::Panel::top("ribbon").show(ui, |ui| self.ribbon_ui(ui));
        egui::Panel::bottom("status_bar").show(ui, |ui| self.status_ui(ui));
        egui::Panel::bottom("bottom_panel")
            .resizable(true)
            .default_size(180.0)
            .min_size(80.0)
            .show(ui, |ui| self.bottom_ui(ui));
        egui::Panel::left("left_panel")
            .resizable(true)
            .default_size(260.0)
            .show(ui, |ui| self.left_ui(ui));
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(240.0)
            .show(ui, |ui| {
                ui.heading("Inspector");
                ui.weak("Nothing selected");
            });
        let action = egui::CentralPanel::default()
            .show(ui, |ui| self.view.ui(ui))
            .inner;
        if action == Some(view3d::ViewAction::Reload) {
            self.refresh_view();
        }
    }

    fn ribbon_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in RibbonTab::ALL {
                ui.selectable_value(&mut self.ribbon, tab, tab.label());
            }
            ui.separator();
            // The strip beside the tabs, visible on every tab (§9.1).
            let selected = self.setup.clone().unwrap_or_else(|| "no setup".to_owned());
            egui::ComboBox::from_label("Active setup")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for s in &self.setups {
                        ui.selectable_value(&mut self.setup, Some(s.clone()), s);
                    }
                });
            ui.add_enabled(false, egui::Button::new("Calculate all"))
                .on_disabled_hover_text("Open a job first");
            ui.label("Job status: no job open");
        });
        ui.horizontal(|ui| {
            ui.weak(self.ribbon.placeholder());
        });
    }

    fn left_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in LeftTab::ALL {
                ui.selectable_value(&mut self.left, tab, tab.label());
            }
        });
        ui.separator();
        match self.left {
            LeftTab::Setup => {
                ui.weak("Machine and axes, workholding, stock, coordinate origin, clearance (M2.3)")
            }
            LeftTab::GeometryOps => {
                ui.weak("Source geometry and the operations in run order (M2.3)")
            }
        };
    }

    fn bottom_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in BottomTab::ALL {
                ui.selectable_value(&mut self.bottom, tab, tab.label());
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.bottom {
                BottomTab::Verify => {
                    for n in &self.notices {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("warning: {n}"));
                    }
                    ui.weak("No verification yet");
                }
                BottomTab::Gcode => {
                    ui.weak("No program yet");
                }
                BottomTab::Commands => self.commands_ui(ui),
            });
    }

    fn commands_ui(&mut self, ui: &mut Ui) {
        if let Some(n) = self.command_count {
            ui.weak(format!("{n} registry commands available"));
        }
        for r in &self.log {
            let line = r.cli_line();
            ui.horizontal(|ui| {
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(line.clone());
                }
                ui.monospace(&line);
                if let Some((code, message)) = &r.error {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{code}: {message}"));
                }
            });
        }
    }

    fn status_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // Units and context are always visible (§9.1); the job fills them from M2.3 on.
            ui.label("Units: mm");
            ui.separator();
            ui.label("Bounding box: none");
            ui.separator();
            ui.label("Machine: none");
            ui.separator();
            ui.label("Dialect: none");
            ui.separator();
            ui.label("Axes: none");
            ui.separator();
            ui.label("Export locked: no verified program");
        });
    }
}

/// The look (§9.1): dark theme only.
pub fn apply_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
}

#[cfg(test)]
mod tests;
