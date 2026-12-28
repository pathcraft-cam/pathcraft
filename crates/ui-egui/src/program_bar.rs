//! The program bar (M2g.10, as the owner approved it in M2g.9's proposal, #351; architecture
//! §9.1, "One role per area"): one row at the foot of the 3D view's column, between the canvas
//! and the bottom panel, for **the selected setup's program** (the setup the job tree selects,
//! D56). It is shown while the job has a setup.
//!
//! On the left the program's name ("Program", or "Program of setup flip" with two or more
//! setups) and its state in the job tree's words ([`ProgramState`]); on the right only the
//! actions that state allows ([`Bar::actions`]):
//!
//! | State | Right |
//! |---|---|
//! | no operation | *Calculate* disabled, with the reason |
//! | not calculated, calculation failed | *Calculate* |
//! | out of date, to verify | *Calculate*, *Export G-code…* (D61: it asks to recalculate first) |
//! | verification failed | *Simulate*, *Export G-code…* disabled with the lock |
//! | passed (with warnings or not) | *Simulate*, *Export G-code…* |
//!
//! *Calculate* is the registry's action under its own name: *Calculate all* while the job has
//! one setup (one action, one name, M2b.19), *Calculate setup* with two or more, and then
//! *Calculate all* stands beside every state's buttons. The buttons run their old code:
//! [`Shell::calculate`], the playback's `sim.stock` (Space is its key, only while the bar offers
//! it) and *Export G-code…*'s file dialog with D61's prompt for a program out of date and D57's
//! lock. At most one button of the window is in the accent, the next step (`Shell::primary`):
//! the ribbon's *New job* or *Import part…*, or the bar's *Calculate* or *Export G-code…*.
//!
//! The verdict and a calculation's error are links: a click shows the Verify tab, or the
//! Messages tab, and runs no command. While a long command runs, the state says what runs and
//! the buttons wait (the overlay's *Cancel* stays over the job tree, M2e.9); once it reports
//! its stage, the state names it inside a progress bar (M2l.3, `crate::busy`).
//!
//! The bar replaces the ribbon's strip (*Calculate all*), the Toolpaths tab's Calculate group,
//! the Export tab, *Simulate* in the 3D view's row, the status bar's export slot and the 3D
//! view's empty-state strip over a scene for a program not calculated, out of date or failing
//! verification. Tests: `program_bar_tests.rs`.

use crate::BottomTab;
use crate::Shell;
use crate::icons::Icon;
use crate::job_tree::ProgramState;
use crate::ribbon::Size;
use crate::theme;
use crate::theme::Tone;
use crate::view3d::SIMULATE;
use crate::workspace::OpStatus;
use egui::Ui;

/// Calculates the selected setup's program, with two or more setups.
pub const CALCULATE_SETUP: &str = "Calculate setup";
/// Calculates every setup's program; with one setup, the bar's *Calculate*.
pub const CALCULATE_ALL: &str = "Calculate all";
/// Writes the selected setup's verified program to a file.
pub const EXPORT: &str = "Export G-code…";

/// The actions whose home is the bar (`crate::actions::home`).
pub const ACTIONS: [&str; 4] = [CALCULATE_SETUP, CALCULATE_ALL, SIMULATE, EXPORT];

/// The start of the verdict's link, which shows the Verify tab.
pub const VERIFIED: &str = "Verified: ";
/// The start of a failing verdict's link, which shows the Verify tab.
pub const VERIFICATION_FAILED: &str = "Verification failed: ";
/// The start of a failed calculation's link, which shows the Messages tab.
pub const CALCULATION_FAILED: &str = "Calculation failed: ";

/// The bar's height, its frame included: one row, in every state.
pub const HEIGHT: f32 = 38.0;

/// The least room (points) beside the program's name for buttons with their names; in a
/// narrower bar they show their icons alone, the names in their tooltips.
const NAMES_MIN: f32 = 460.0;

/// What the bar shows: the program's name, its state, where the state links to, and the
/// actions with why each is disabled.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// "Program", or "Program of setup flip" with two or more setups.
    pub title: String,
    pub icon: Icon,
    pub color: egui::Color32,
    /// The state in words: "Not calculated: 2 operations", "Verified: passed".
    pub state: String,
    /// The tab a click on the state shows; `None`: the state is no link.
    pub link: Option<BottomTab>,
    /// While a long command reports its stage (M2l.3): the share done, 0 to 1; the state is
    /// then drawn in a progress bar.
    pub progress: Option<f32>,
    /// The buttons, left to right, each with why it is disabled.
    pub actions: Vec<(&'static str, Result<(), String>)>,
}

/// "1 operation", "3 operations".
fn ops(n: usize) -> String {
    match n {
        1 => "1 operation".to_owned(),
        n => format!("{n} operations"),
    }
}

impl Shell {
    /// The bar of the selected setup's program; `None` without a job or a setup.
    pub fn program_bar(&self) -> Option<Bar> {
        self.program_bar_of(self.setup.as_deref()?)
    }

    /// The bar of setup `setup`'s program, as it would show with that setup selected (the
    /// Program row's context menu offers its actions).
    pub fn program_bar_of(&self, setup: &str) -> Option<Bar> {
        let j = self.ws.job.as_ref()?;
        let setup = setup.to_owned();
        let i = j.setup_index(&setup)?;
        let quiet = self.quiet_setup();
        let title = if quiet {
            "Program".to_owned()
        } else {
            format!("Program of setup {setup}")
        };
        let state = self.program_state(&setup);
        let ids: Vec<String> = j
            .ops(i)
            .iter()
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        let statuses: Vec<(String, OpStatus)> = ids
            .iter()
            .filter_map(|id| Some((id.clone(), self.op_status(id)?)))
            .filter(|(_, s)| *s != OpStatus::Disabled)
            .collect();
        let st = state.status();
        let (icon, color) = (st.icon, st.color);
        let (text, link) = match &state {
            ProgramState::NoOperations if ids.is_empty() => {
                ("Not calculated: no operation yet".to_owned(), None)
            }
            ProgramState::NoOperations => (
                format!(
                    "Not calculated: {} switched off",
                    match ids.len() {
                        1 => "its operation is".to_owned(),
                        n => format!("all {n} operations are"),
                    }
                ),
                None,
            ),
            ProgramState::NotCalculated => {
                (format!("Not calculated: {}", ops(statuses.len())), None)
            }
            ProgramState::OutOfDate => {
                let stale: Vec<&str> = statuses
                    .iter()
                    .filter(|(_, s)| *s == OpStatus::OutOfDate)
                    .map(|(id, _)| id.as_str())
                    .collect();
                let what = match stale.as_slice() {
                    [one] => format!("{one} changed"),
                    many => format!("{} changed", ops(many.len())),
                };
                (format!("Out of date: {what} since the calculation"), None)
            }
            // A feed, the machine or the run order changed: posted and verified again without
            // planning anew (M2g.3).
            ProgramState::ToVerify => ("To verify: post and verify it again".to_owned(), None),
            ProgramState::Judged(v) => match v {
                crate::findings::Verdict::NotVerified(code) => {
                    let why = match self.ws.calcs.get(&setup).map(|c| &c.outcome) {
                        Some(Err((_, message))) if !message.is_empty() => message.clone(),
                        _ => code.clone(),
                    };
                    (
                        format!("{CALCULATION_FAILED}{why}"),
                        Some(BottomTab::Messages),
                    )
                }
                v if v.passed() => (format!("{VERIFIED}{}", v.words()), Some(BottomTab::Verify)),
                v => {
                    let blocking = match v {
                        crate::findings::Verdict::Failed(0) => "blocking findings".to_owned(),
                        crate::findings::Verdict::Failed(n) => match n {
                            1 => "1 blocking finding".to_owned(),
                            n => format!("{n} blocking findings"),
                        },
                        other => other.words(),
                    };
                    (
                        format!("{VERIFICATION_FAILED}{blocking}"),
                        Some(BottomTab::Verify),
                    )
                }
            },
        };
        // While a long command runs, what runs (the buttons wait).
        let (icon, color, text, link) = match self.busy_status() {
            Some(doing) => (Icon::Calculate, theme::color::LABEL, doing, None),
            None => (icon, color, text, link),
        };
        let (_, all) = self.out_of_date();
        let multi = !quiet;
        let mut actions = Vec::new();
        if multi {
            let why = match all {
                0 => Err("The job has no enabled operations".to_owned()),
                _ => Ok(()),
            };
            actions.push((CALCULATE_ALL, why));
        }
        let calculate = if multi {
            CALCULATE_SETUP
        } else {
            CALCULATE_ALL
        };
        match &state {
            ProgramState::NoOperations => {
                let why = if ids.is_empty() {
                    "Add an operation first (Toolpaths tab)"
                } else {
                    "Switch an operation on first (its In program switch)"
                };
                actions.push((calculate, Err(why.to_owned())));
            }
            ProgramState::NotCalculated => actions.push((calculate, Ok(()))),
            // Export stays offered (D61): it asks to recalculate first, and then writes only
            // what the verifier passes.
            ProgramState::OutOfDate | ProgramState::ToVerify => {
                actions.push((calculate, Ok(())));
                actions.push((EXPORT, self.export_ready()));
            }
            ProgramState::Judged(crate::findings::Verdict::NotVerified(_)) => {
                actions.push((calculate, Ok(())));
            }
            ProgramState::Judged(_) => {
                // The view shows the selected setup's program; another's plays once selected.
                let shown = self.setup.as_deref() != Some(setup.as_str());
                let simulate = match shown || self.view.has_path() {
                    true => Ok(()),
                    false => Err("Calculate the program first".to_owned()),
                };
                actions.push((SIMULATE, simulate));
                actions.push((EXPORT, self.export_ready()));
            }
        }
        Some(Bar {
            title,
            icon,
            color,
            state: text,
            link,
            progress: self.busy_stage().map(|s| s.fraction),
            actions,
        })
    }

    /// Why *Export G-code…* is disabled: the export lock (D57), or no file dialog.
    fn export_ready(&self) -> Result<(), String> {
        match self.export_lock() {
            Some(why) => Err(format!("Export locked: {why}")),
            None => self.dialog_ready().map_err(str::to_owned),
        }
    }

    /// Whether the bar offers *Simulate* now: Space, its key, plays back only then.
    pub fn simulate_offered(&self) -> bool {
        self.program_bar().is_some_and(|b| {
            b.actions
                .iter()
                .any(|(l, why)| *l == SIMULATE && why.is_ok())
        })
    }

    /// The window's one button in the accent (M2b.19, review R4; M2g.9's Q5: the ribbon's or
    /// the program bar's): the next step of the job's state. New job while no job is open;
    /// Import part… while the job has no part; the bar's *Calculate* while the selected
    /// setup's program is not calculated, out of date or to verify, else *Calculate all* while
    /// another setup's is and a calculation could change that (not one that failed with
    /// nothing changed since); Export G-code… once the selected setup's program passed
    /// verification and nothing is out of date. None in between (a job without a setup or an
    /// operation: the 3D view's empty state names the step). The button is drawn in the
    /// accent only while it is enabled.
    pub fn primary(&self) -> Option<&'static str> {
        let Some(job) = &self.ws.job else {
            return Some("New job");
        };
        if job.ids("parts").is_empty() {
            return Some("Import part…");
        }
        let selected = self.setup.as_deref().map(|s| self.program_state(s));
        if matches!(
            selected,
            Some(ProgramState::NotCalculated | ProgramState::OutOfDate | ProgramState::ToVerify)
        ) {
            return Some(if self.quiet_setup() {
                CALCULATE_ALL
            } else {
                CALCULATE_SETUP
            });
        }
        let (stale, _) = self.out_of_date();
        if stale > self.failed_ops() || self.programs_to_verify() > 0 {
            return Some(CALCULATE_ALL);
        }
        if stale == 0 && self.export_lock().is_none() {
            return Some(EXPORT);
        }
        None
    }

    /// Draws the bar ([`Shell::program_bar`]) and runs what is clicked.
    pub(crate) fn program_bar_ui(&mut self, ui: &mut Ui) {
        let Some(bar) = self.program_bar() else {
            return;
        };
        let mut clicked = None;
        let mut link = false;
        ui.horizontal_centered(|ui| {
            theme::icon(ui, Icon::Program, theme::size::ICON, theme::color::HEADING);
            ui.label(
                egui::RichText::new(&bar.title)
                    .color(theme::color::HEADING)
                    .strong(),
            );
            theme::divider(ui);
            // Names on the buttons while the bar has room for them and some of the state.
            let size = if ui.available_width() < NAMES_MIN {
                Size::BarIcon
            } else {
                Size::Bar
            };
            // The buttons first, right-aligned, so that the state takes the room they leave
            // and is cut with an ellipsis rather than pushing them out.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!self.busy(), |ui| {
                    for (label, why) in bar.actions.iter().rev() {
                        let tone = if self.primary() == Some(label) {
                            Tone::Primary
                        } else {
                            Tone::Normal
                        };
                        let enabled = why.as_ref().map(|_| ()).map_err(String::as_str);
                        if crate::ribbon::ribbon_button_tone(ui, label, size, tone, enabled) {
                            clicked = Some(*label);
                        }
                    }
                });
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XS + 1.0;
                    theme::icon(ui, bar.icon, theme::size::ICON, bar.color);
                    let text = egui::RichText::new(&bar.state).color(bar.color);
                    if let Some(fraction) = bar.progress {
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(ui.available_width())
                                .text(text),
                        )
                        .on_hover_text(bar.state.as_str());
                        return;
                    }
                    match bar.link {
                        Some(tab) => {
                            let r = ui
                                .add(egui::Button::new(text.underline()).frame(false).truncate())
                                .on_hover_text(format!(
                                    "{}\nShows the {} tab; runs no command",
                                    bar.state,
                                    tab.label()
                                ));
                            link = r.clicked();
                        }
                        None => {
                            ui.add(egui::Label::new(text).truncate());
                        }
                    }
                });
            });
        });
        if link && let Some(tab) = bar.link {
            self.show_tab(tab);
        }
        match clicked {
            Some(CALCULATE_ALL) => {
                let setups = self.setups.clone();
                self.calculate(setups);
            }
            Some(CALCULATE_SETUP) => {
                if let Some(id) = self.setup.clone() {
                    self.calculate(vec![id]);
                }
            }
            Some(SIMULATE) => self.start_playback(),
            Some(EXPORT) => self.export_dialog(),
            _ => {}
        }
    }
}
