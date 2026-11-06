//! The 3D view's empty states (M2b.10, review UX-3): while the canvas has no toolpath to show,
//! a card on it says what to do next, with the button for it, in place of the info lines the
//! view used to print (`job_frame`, `no_toolpath`, the red `no_setup`).
//!
//! What exists is drawn all the same: `view.scene` returns the parts of a job without a setup
//! (in the job frame) and the stock with its coordinate origin of a setup without operations
//! (in its workpiece frame), so over a scene the empty state is a strip along the canvas's
//! bottom edge, and a card in its middle only while the canvas is empty.
//!
//! Each button is an action of the shell's table (`crate::actions`), and runs what its ribbon
//! counterpart runs, through the same code: *Import the part…* is the Geometry tab's *Import
//! part…*, *Choose the stock and origin* the Job tab's *Add setup* (a job's first setup is its
//! stock and origin, M2c.10), *Calculate the program* the Toolpaths tab's *Calculate setup*
//! (with one setup, the strip's *Calculate all*); *Choose an operation* opens the Toolpaths tab, *Show the findings* the
//! Verify tab and *Show the error* the Messages tab, which run nothing.

use crate::BottomTab;
use crate::RibbonTab;
use crate::Shell;
use crate::icons::Icon;
use crate::theme;
use crate::view3d::ViewState;
use crate::workspace::OpStatus;
use pathcraft_engine::commands::run::VERIFICATION_FAILED;

/// The empty state's button that imports a part (the Geometry tab's *Import part…*).
pub const IMPORT: &str = "Import the part…";
/// Opens the editor of a new setup (the Job tab's *Add setup*): the job's first, its stock and
/// origin (M2c.10).
pub const ADD_SETUP: &str = "Choose the stock and origin";
/// Shows the Toolpaths tab, where the operations are added.
pub const CHOOSE_OPERATION: &str = "Choose an operation";
/// Calculates the selected setup's program (the Toolpaths tab's *Calculate setup*).
pub const CALCULATE: &str = "Calculate the program";
/// Shows the Verify tab.
pub const FINDINGS: &str = "Show the findings";
/// Shows the Messages tab.
pub const ERROR: &str = "Show the error";

/// The least canvas (points, width and height) the empty state is drawn on.
pub const MIN_CANVAS: [f32; 2] = [160.0, 100.0];

/// What the canvas asks for next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// The job has no part.
    ImportPart,
    /// The job has parts but no setup: its stock and origin are not chosen (M2c.10).
    AddSetup,
    /// The selected setup has its stock and origin but no operation.
    AddOperation,
    /// The setup's operations have no toolpath yet, or changed since.
    Calculate,
    /// The last calculation failed verification and nothing changed since.
    Findings,
    /// The last calculation failed otherwise and nothing changed since.
    Error,
    /// The toolpath drawn (a failing program's too) is out of date: the job changed since it
    /// was calculated. It is drawn dimmed (M2b.13).
    OutOfDate,
}

impl Next {
    pub fn headline(self) -> &'static str {
        match self {
            Next::ImportPart => "Import the part to machine",
            Next::AddSetup => "Choose the stock and origin for the part",
            Next::AddOperation => "Add an operation",
            Next::Calculate => "Calculate the toolpath",
            Next::Findings => "The program did not pass verification",
            Next::Error => "The calculation failed",
            Next::OutOfDate => "Out of date: the job changed since this calculation",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Next::ImportPart => {
                "A 3D model (STL, 3MF, STEP) or a drawing (DXF, SVG). It shows here as soon as \
                 it is in the job."
            }
            Next::AddSetup => {
                "The stock the part is cut from and the coordinate origin the program measures \
                 from. They show here as soon as they are set."
            }
            Next::AddOperation => {
                "The stock and its origin are set. Choose what to cut in the Toolpaths tab: \
                 facing, profile, pocket, drill, or the 3D roughing and finishing."
            }
            Next::Calculate => {
                "Calculate generates the toolpath, posts it and verifies it; the toolpath \
                 shows here."
            }
            Next::Findings => {
                "Nothing was written. The Verify tab lists what the verifier found and where; \
                 Locate plays the program back to a finding. Change what it points to and \
                 calculate again."
            }
            Next::Error => "The Messages tab says what went wrong and what to do about it.",
            Next::OutOfDate => "The toolpath is drawn dimmed until it is calculated again.",
        }
    }

    pub fn button(self) -> &'static str {
        match self {
            Next::ImportPart => IMPORT,
            Next::AddSetup => ADD_SETUP,
            Next::AddOperation => CHOOSE_OPERATION,
            Next::Calculate => CALCULATE,
            Next::Findings => FINDINGS,
            Next::Error => ERROR,
            Next::OutOfDate => CALCULATE,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Next::ImportPart => Icon::Import,
            Next::AddSetup => Icon::AddSetup,
            Next::AddOperation => Icon::Operation,
            Next::Calculate => Icon::Calculate,
            Next::Findings => Icon::Report,
            Next::Error => Icon::Error,
            Next::OutOfDate => Icon::OutOfDate,
        }
    }
}

impl Shell {
    /// What the canvas asks for next: `None` without a job, while the view has no scene (it
    /// shows why), while it plays back, or while it shows a toolpath that is the job's. Over
    /// a toolpath it says that the toolpath is out of date, or that the program it draws
    /// failed verification (M2b.13).
    pub fn next_step(&self) -> Option<Next> {
        let j = self.ws.job.as_ref()?;
        if self.view.playback().is_some() {
            return None;
        }
        match self.view.state() {
            ViewState::Ready(_) if self.view.has_path() => {
                return if self.view.out_of_date() {
                    Some(Next::OutOfDate)
                } else if self.view.failed().is_some() {
                    Some(Next::Findings)
                } else {
                    None
                };
            }
            ViewState::Ready(_) | ViewState::Empty => {}
            _ => return None,
        }
        if j.ids("parts").is_empty() {
            return Some(Next::ImportPart);
        }
        let Some(s) = self.setup_index() else {
            return Some(Next::AddSetup);
        };
        let ops = j.ops(s);
        if ops.is_empty() {
            return Some(Next::AddOperation);
        }
        // A failed calculation of the job as it is now (an operation's status says so).
        let failed = ops
            .iter()
            .find_map(|op| match self.op_status(op["id"].as_str()?) {
                Some(OpStatus::Failed(code) | OpStatus::NotVerified(code)) => Some(code),
                _ => None,
            });
        Some(match failed {
            Some(code) if code == VERIFICATION_FAILED => Next::Findings,
            Some(_) => Next::Error,
            None => Next::Calculate,
        })
    }

    /// Draws the empty state on the canvas and runs its button. On an empty canvas it is a
    /// card a third of the way down; over a scene it is a strip along the canvas's bottom
    /// edge, so the part, the stock and the origin stay in view. It is drawn in the central
    /// panel after the canvas, so it takes the clicks over it and stays under windows.
    pub(crate) fn empty_state_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(next), Some(canvas)) = (self.next_step(), self.view.canvas()) else {
            return;
        };
        // A canvas too small for the card (a window squeezed below its layout) shows none; the
        // ribbon has the same actions.
        if canvas.width() < MIN_CANVAS[0] || canvas.height() < MIN_CANVAS[1] {
            return;
        }
        let enabled = match next {
            Next::ImportPart => self.dialog_ready(),
            _ => Ok(()),
        };
        let empty = matches!(self.view.state(), ViewState::Empty);
        let margin = theme::space::L;
        let inner = canvas.shrink(margin);
        let height_id = egui::Id::unique("empty_state_strip_height");
        let strip_height = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(height_id))
            .unwrap_or(64.0);
        let builder = if empty {
            let width = inner.width().min(440.0);
            let top = (canvas.top() + canvas.height() / 3.0 - 60.0).max(inner.top());
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(canvas.center().x - width / 2.0, top),
                    egui::pos2(canvas.center().x + width / 2.0, inner.bottom()),
                ))
                .layout(egui::Layout::top_down(egui::Align::Center))
        } else {
            // Along the bottom edge: the strip's height is last frame's (a guess the first
            // frame, which asks for another).
            let width = inner.width().min(640.0);
            let top = (inner.bottom() - strip_height).max(inner.top());
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(canvas.center().x - width / 2.0, top),
                    egui::pos2(canvas.center().x + width / 2.0, inner.bottom()),
                ))
                .layout(egui::Layout::top_down(egui::Align::Center))
        };
        let mut clicked = false;
        let mut button = |ui: &mut egui::Ui| {
            let b = theme::ActionButton::new(next.button())
                .icon(next.icon())
                .primary();
            let r = ui.add_enabled(enabled.is_ok(), b);
            let r = match enabled {
                Ok(()) => r.on_hover_text(tooltip(next.button())),
                Err(why) => r.on_disabled_hover_text(why),
            };
            clicked = r.clicked();
        };
        let text = |ui: &mut egui::Ui, size: f32| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(next.text())
                        .color(theme::color::LABEL)
                        .size(size),
                )
                .wrap(),
            );
        };
        let shown = ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
            let frame = theme::group_frame().fill(theme::color::RIBBON);
            frame.show(ui, |ui| {
                let width = ui.max_rect().width() - 2.0 * theme::space::L;
                ui.set_width(width.max(40.0));
                if empty {
                    ui.vertical_centered(|ui| {
                        theme::icon(ui, next.icon(), theme::size::ICON_LARGE, theme::color::HINT);
                        theme::heading(ui, next.headline());
                        text(ui, theme::size::BODY);
                        ui.add_space(theme::space::S);
                        button(ui);
                    });
                } else {
                    // A strip: the headline and the button in one row, the text under them.
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            theme::icon(ui, next.icon(), theme::size::ICON, theme::color::HINT);
                            theme::title(ui, next.headline());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    button(ui);
                                },
                            );
                        });
                        text(ui, theme::size::SMALL + 1.0);
                    });
                }
            });
        });
        if !empty {
            let h = shown.response.rect.height();
            if (h - strip_height).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(height_id, h));
                ui.ctx().request_repaint();
            }
        }
        if clicked {
            self.empty_state_action(next);
        }
    }

    /// The button of empty state `next`: what its ribbon counterpart does.
    fn empty_state_action(&mut self, next: Next) {
        match next {
            Next::ImportPart => self.import_dialog(),
            Next::AddSetup => {
                self.ws.forms.remove("new-setup");
                self.select(crate::Selection::NewSetup);
            }
            Next::AddOperation => self.ribbon = RibbonTab::Toolpaths,
            Next::Calculate | Next::OutOfDate => {
                if let Some(id) = self.setup.clone() {
                    self.calculate(vec![id]);
                }
            }
            Next::Findings => self.show_tab(BottomTab::Verify),
            Next::Error => self.show_tab(BottomTab::Messages),
        }
    }
}

/// A button's tooltip: what it runs, from the table of actions, or that it runs none.
fn tooltip(label: &str) -> String {
    crate::actions::tooltip(label).unwrap_or_else(|| "Runs no command".to_owned())
}
