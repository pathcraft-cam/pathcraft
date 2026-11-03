//! A program the oracle failed, in the 3D view (architecture §9.1, M2b.13, review finding M4):
//! drawn dimmed, with a mark at each finding, and played back from there.
//!
//! `job.run` writes and hands out nothing of a program the oracle failed, and leaves no preview
//! of it in the session (`view.scene` would show the program of an earlier calculation, review
//! finding V4). But it keeps the failing program for playback, and `sim.stock` reads it: the
//! program as the oracle read it, its steps and lines, and the oracle's final stock. The shell
//! runs that once after a failed calculation and hands the decoded result to the view
//! ([`View3d::show_failed`]), which draws the path dimmed in place of a preview and opens
//! playback of it on *Locate* ([`View3d::play_failed`]) without another command. The marks are
//! the findings' points as the oracle reported them ([`FindingMark`]); nothing here judges a
//! program or moves a finding.
//!
//! A toolpath an edit made stale is drawn dimmed too ([`View3d::set_out_of_date`]): the shell
//! says when, from the out-of-date marking of its calculations (review finding V4).

use super::View3d;
use super::ViewState;
use super::buffers;
use super::playback::CLASS_SIM_FEED;
use super::playback::CLASS_SIM_RAPID;
use super::playback::PlaybackBuffers;
use super::playback::SimData;
use super::playback::StockField;
use super::playback::build_path;
use pathcraft_engine::CommandError;
use pathcraft_engine::preview::MoveClass;
use serde_json::Value;
use std::sync::Arc;

/// How much of its own colour a dimmed line keeps; the rest is the view's background.
pub const DIM: f32 = 0.35;

/// A line colour dimmed towards the view's background ([`DIM`]).
pub fn dim(c: [f32; 4]) -> [f32; 4] {
    let bg = buffers::BACKGROUND;
    [0, 1, 2, 3].map(|i| {
        let (a, b) = (
            c.get(i).copied().unwrap_or(1.0),
            bg.get(i).copied().unwrap_or(1.0),
        );
        if i == 3 { a } else { a * DIM + b * (1.0 - DIM) }
    })
}

/// A program the oracle failed, as `sim.stock` returned it with its path: the program as the
/// oracle read it and its final stock.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedProgram {
    pub data: SimData,
    pub stock: StockField,
}

impl FailedProgram {
    /// Decodes a `sim.stock` result with its path. A command error, or a result that does not
    /// decode, is the reason the failing program cannot be drawn.
    pub fn from_result(result: &Result<Value, CommandError>) -> Result<FailedProgram, String> {
        let v = result
            .as_ref()
            .map_err(|e| format!("{}: {}", e.code, e.message))?;
        let value = v.get("value").ok_or("the result has no value")?;
        let data = SimData::from_value(value)?;
        let stock = StockField::from_value(value)?;
        if stock.at > data.steps() {
            return Err(format!("stock at step {} of {}", stock.at, data.steps()));
        }
        Ok(FailedProgram { data, stock })
    }
}

/// A finding marked in the view: its point in the setup's workpiece frame, and whether it
/// blocks (the error colour) or warns (the warning colour).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FindingMark {
    pub at: [f64; 3],
    pub blocking: bool,
}

/// The failing program drawn: its path's buffers relative to the scene's origin.
#[derive(Debug, Clone)]
pub(super) struct FailedView {
    pub program: Arc<FailedProgram>,
    /// What the GPU draws (`playback_frame`, feature `wgpu`).
    #[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
    pub buffers: Arc<PlaybackBuffers>,
    pub origin: [f64; 3],
    #[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
    pub generation: u64,
}

impl View3d {
    /// Shows `program`, a failing program of the setup the scene is for, dimmed in place of a
    /// preview; `Err` says why it cannot be drawn, `None` shows none. Needs a loaded scene (its
    /// origin); the shell calls it after each `view.scene`. The same program at the same origin
    /// keeps its buffers.
    pub fn show_failed(&mut self, program: Option<Result<Arc<FailedProgram>, String>>) {
        self.failed_error = None;
        let program = match program {
            None => {
                self.failed = None;
                return;
            }
            Some(Err(e)) => {
                self.failed = None;
                self.failed_error = Some(format!("The failing program cannot be drawn: {e}"));
                return;
            }
            Some(Ok(p)) => p,
        };
        let Some((origin, _)) = self.origin() else {
            self.failed = None;
            return;
        };
        if self
            .failed
            .as_ref()
            .is_some_and(|f| Arc::ptr_eq(&f.program, &program) && f.origin == origin)
        {
            return;
        }
        let mut b = PlaybackBuffers::default();
        match build_path(&program.data, origin, &mut b) {
            Ok(()) => {
                self.generation = self.generation.wrapping_add(1);
                self.failed = Some(FailedView {
                    program,
                    buffers: Arc::new(b),
                    origin,
                    generation: self.generation,
                });
            }
            Err(e) => {
                self.failed = None;
                self.failed_error = Some(format!("The failing program cannot be drawn: {e}"));
            }
        }
    }

    /// The failing program the view draws, if any.
    pub fn failed(&self) -> Option<&FailedProgram> {
        self.failed.as_ref().map(|f| f.program.as_ref())
    }

    /// Why the failing program is not drawn, when it cannot be.
    pub fn failed_error(&self) -> Option<&str> {
        self.failed_error.as_deref()
    }

    /// Marks the findings at their points (the failing program's, while its calculation is the
    /// job's).
    pub fn set_marks(&mut self, marks: Vec<FindingMark>) {
        self.marks = marks;
    }

    pub fn marks(&self) -> &[FindingMark] {
        &self.marks
    }

    /// The toolpath shown is out of date: the job changed since it was calculated. It is
    /// drawn dimmed until the setup is calculated again.
    pub fn set_out_of_date(&mut self, stale: bool) {
        self.out_of_date = stale;
    }

    pub fn out_of_date(&self) -> bool {
        self.out_of_date
    }

    /// Whether the toolpath drawn is dimmed: a failing program (not while it plays back), or
    /// one an edit made stale.
    pub fn dimmed(&self) -> bool {
        let shows =
            matches!(&self.state, ViewState::Ready(l) if l.segments > 0) || self.failed.is_some();
        shows && (self.out_of_date || (self.failed.is_some() && self.playback.is_none()))
    }

    /// The colours of the line classes this frame: the move classes of a stale preview and
    /// the path of a failing program (outside its playback) dimmed ([`dim`]).
    pub fn line_palette(&self) -> [[f32; 4]; buffers::PALETTE_LEN] {
        let mut p = buffers::palette();
        let mut classes: Vec<usize> = Vec::new();
        if self.out_of_date {
            classes.extend(MoveClass::ALL.iter().map(|c| usize::from(c.id())));
        }
        if self.failed.is_some() && self.playback.is_none() {
            classes.extend([CLASS_SIM_RAPID as usize, CLASS_SIM_FEED as usize]);
        }
        for c in classes {
            if let Some(e) = p.get_mut(c) {
                *e = dim(*e);
            }
        }
        p
    }

    /// Opens playback of the failing program, from the result the shell already has (no
    /// command): at its final stock, paused. Returns false when there is none or it does not
    /// load (the view says why).
    pub fn play_failed(&mut self) -> bool {
        let Some(f) = self.failed.as_ref() else {
            return false;
        };
        let (data, stock) = (f.program.data.clone(), f.program.stock.clone());
        match self.open_playback(data, stock) {
            Ok(()) => true,
            Err(e) => {
                self.sim_error = Some(format!("the simulation does not load: {e}"));
                false
            }
        }
    }

    /// Moves the open playback to step `k`, paused (a located finding). Returns false without
    /// a playback.
    pub fn seek_playback(&mut self, k: usize) -> bool {
        let now = self.now;
        let Some(p) = self.playback.as_deref_mut() else {
            return false;
        };
        p.player.pause();
        p.player.seek(k);
        p.policy.changed = now;
        true
    }

    /// The row above the canvas for a failing program: what is drawn, or why it cannot be.
    pub(super) fn failed_ui(&self, ui: &mut egui::Ui) {
        if let Some(e) = &self.failed_error {
            ui.colored_label(ui.visuals().warn_fg_color, e.clone());
        }
        let Some(f) = &self.failed else { return };
        if self.playback.is_some() {
            return;
        }
        let marks = self.marks.len();
        let mut text = format!(
            "Program that failed verification, drawn dimmed: {} segments",
            f.program.data.classes.len()
        );
        if marks > 0 {
            text.push_str(&format!(
                " · {} marked · Locate plays it back to a finding",
                crate::findings::count_of(marks as u64, "finding")
            ));
        }
        ui.colored_label(crate::theme::color::ERROR, text);
    }

    /// The findings' marks over the scene: a diamond at each point, in its severity's colour.
    pub(super) fn paint_marks(&self, ui: &egui::Ui, rect: egui::Rect) {
        if self.marks.is_empty() {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect);
        let outline = egui::Stroke::new(1.0, crate::theme::color::APP);
        // Warnings first, so a blocking mark on the same place is on top.
        let mut marks: Vec<&FindingMark> = self.marks.iter().collect();
        marks.sort_by_key(|m| m.blocking);
        for m in marks {
            let Some(at) = self.to_canvas(rect, m.at) else {
                continue;
            };
            let color = if m.blocking {
                crate::theme::color::ERROR
            } else {
                crate::theme::color::WARNING
            };
            let r = 5.0;
            let points = vec![
                at + egui::vec2(0.0, -r),
                at + egui::vec2(r, 0.0),
                at + egui::vec2(0.0, r),
                at + egui::vec2(-r, 0.0),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, outline));
        }
    }
}

#[cfg(test)]
mod tests;
