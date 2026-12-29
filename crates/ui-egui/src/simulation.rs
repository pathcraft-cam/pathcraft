//! Simulation playback in the shell (architecture §9.1, M2.6): runs `sim.stock` to open the
//! 3D view's playback and `sim.advance` for the stock at the step shown, through the shell's
//! `Dispatch`, so each call is in the Commands tab like every action (a run of `sim.advance`
//! calls as one entry, `crate::COLLAPSED`), and tells the G-code tab where playback is
//! ([`Shell::current_line`]). It hands the view what the playback's timeline shows of the
//! calculation (M2b.22, [`Shell::timeline_source`]).
//!
//! A frame of playback (M2e.2, [`Shell::play_frame`]): the clock moves on, then `sim.advance`
//! brings the stock from the step it is at to the clock's, in calls of the view's chunk of
//! steps while the frame's budget lasts (`STOCK_BUDGET`, by the front end's `WorkClock`), and the
//! clock waits where the stock got to. After the view, a step moved by a control gets its stock
//! in one call ([`Shell::follow_stock`]).

use crate::Shell;
use crate::Started;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::findings::Level;
use crate::view3d::playback::Advancing;
use crate::view3d::playback::MAX_CALLS;
use crate::view3d::playback::PlaybackLine;
use crate::view3d::playback::STOCK_BUDGET;
use crate::view3d::playback::VIEW_MAX_CELLS;
use crate::view3d::timeline::FindingLine;
use crate::view3d::timeline::OpLines;
use crate::view3d::timeline::TimelineSource;
use serde_json::Value;
use serde_json::json;

/// Operation `id` of `job` as the timeline names it: its name (its id, M2c.1) and kind in
/// words (`rough · Pocket`); the name alone when the job has no such operation.
pub(crate) fn op_label(job: &Value, id: &str) -> String {
    let op = job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["operations"].as_array().into_iter().flatten())
        .find(|o| o["id"] == id);
    match op {
        Some(op) => crate::labels::op_name(id, &crate::editors::op_kind(op)),
        None => id.to_owned(),
    }
}

impl Shell {
    /// The G-code line playback is at: the setup, the file (an index into the files of that
    /// setup's `job.run` result, named as in the oracle's report) and the 1-based line of the
    /// last step run. `None` without playback, or before the first step. The G-code tab follows
    /// it.
    pub fn current_line(&self) -> Option<PlaybackLine> {
        self.view.current_line()
    }

    /// Keeps the G-code tab's current line in step with playback (M2.5's hook): when the step
    /// shown moves to another line of the selected setup's program, the tab follows it.
    pub(crate) fn follow_playback(&mut self) {
        let now = self
            .current_line()
            .filter(|l| self.setup.as_deref() == Some(l.setup.as_str()))
            .map(|l| (l.file, l.line));
        if now != self.followed {
            if let Some((file, line)) = now {
                self.set_gcode_line(file, line);
            }
            self.followed = now;
        }
    }

    fn sim_params(&self) -> serde_json::Value {
        let mut params = json!({ "session": true, "max_cells": VIEW_MAX_CELLS });
        if let Some(s) = &self.setup {
            params["setup"] = json!(s);
        }
        params
    }

    /// Starts playback of the selected setup's last calculated program: `sim.stock` with the
    /// path, at step 0, the stock before the first move (M2b.22, review finding S1). It runs
    /// off the UI thread where the front end has a worker ([`crate::busy`]): it re-runs the
    /// pipeline when the session has no simulation of the setup.
    pub fn start_playback(&mut self) {
        self.start_playback_then(None);
    }

    /// [`Shell::start_playback`], then *Locate*'s seek to finding `locate` once it is open.
    pub(crate) fn start_playback_then(&mut self, locate: Option<crate::findings::Finding>) {
        let mut params = self.sim_params();
        params["at"] = json!(0);
        let doing = match self.setup.clone() {
            Some(s) => format!("Opening the playback{}", self.of_setup(&s)),
            None => "Opening the playback".to_owned(),
        };
        self.drive(Next::Run(Run {
            id: "sim.stock".to_owned(),
            params,
            doing,
            then: Task::Playback {
                locate: locate.map(Box::new),
            },
        }));
    }

    /// The playback's `sim.stock` result: the view opens it, and *Locate* seeks it to its
    /// finding, whose line the G-code tab then shows.
    pub(crate) fn playback_loaded(
        &mut self,
        result: Result<Value, pathcraft_engine::CommandError>,
        locate: Option<crate::findings::Finding>,
    ) {
        self.view.load_playback(result);
        self.repaint = true;
        let Some(f) = locate else {
            return;
        };
        if self.seek_to_finding(&f)
            && let (Some(setup), Some(g)) = (self.setup.clone(), f.gcode)
            && g.file < self.program_files(&setup).len()
        {
            self.set_gcode_line(g.file, g.line);
        }
    }

    /// What the playback's timeline shows of `setup`'s last calculation (M2b.22): the lines
    /// each operation wrote (`job.run`'s `ops`, kept in the Verify tab's report), named by the
    /// job as it was calculated (`rough · Pocket`), and the oracle's findings at lines other
    /// than notes, as the Verify tab lists them. `None` before a calculation.
    pub(crate) fn timeline_source(&self, setup: &str) -> Option<TimelineSource> {
        let calc = self.ws.calcs.get(setup)?;
        let ops = calc
            .report
            .runs
            .iter()
            .map(|r| OpLines {
                label: op_label(&calc.snapshot, &r.op),
                file: r.file,
                first: r.first,
                last: r.last,
            })
            .collect();
        let findings = calc
            .report
            .findings
            .iter()
            .filter(|f| f.oracle && f.level != Level::Info)
            .filter_map(|f| {
                let g = f.gcode?;
                Some(FindingLine {
                    file: g.file,
                    line: g.line,
                    blocking: f.level == Level::Block,
                    text: format!(
                        "{}: {}",
                        crate::findings::kind_title(&f.code),
                        f.display_in(self.units())
                    ),
                })
            })
            .collect();
        Some(TimelineSource {
            setup: setup.to_owned(),
            ops,
            findings,
        })
    }

    /// The first part of a frame: playback's clock moves on by the frame's time, the stock
    /// follows it within the frame's budget, and the clock waits where the stock got to.
    pub(crate) fn play_frame(&mut self, ctx: &egui::Context) {
        let (now, dt) = ctx.input(|i| (i.time, f64::from(i.stable_dt)));
        if self.advance_params.is_some() {
            self.take_advance(false);
            // Its result is looked for on the next frame.
            ctx.request_repaint();
        }
        if self.view.playback_tick(now, dt) {
            self.sync_stock(true);
        }
        self.view.playback_settle();
    }

    /// After the view: a step a control moved to (Back, Forward, Start, End, the timeline) gets
    /// its stock in one call, drawn on the next frame.
    pub(crate) fn follow_stock(&mut self, ctx: &egui::Context) {
        if self
            .view
            .playback()
            .and_then(|p| p.stock_wanted())
            .is_none()
        {
            return;
        }
        self.sync_stock(false);
        self.view.playback_settle();
        ctx.request_repaint();
    }

    /// Brings the playback's stock to the step shown with `sim.advance`. `budgeted` (playing):
    /// in calls of the view's chunk of steps until [`STOCK_BUDGET`] of the front end's clock is
    /// spent (without a clock, one call to the step); a call still running when the budget is
    /// spent goes on beside the frames (M2l.11, [`Shell::advance_beside`]). Else in one call,
    /// from the engine's keyframes going back. Either way only once a call beside the frames is
    /// in.
    pub(crate) fn sync_stock(&mut self, budgeted: bool) {
        let timed = budgeted && self.work_clock.is_some();
        // A call beside the frames first: its result is the stock's next. The frames do not
        // wait for it; a later frame takes it.
        if !self.take_advance(false) {
            return;
        }
        let start = self.work_seconds();
        for _ in 0..MAX_CALLS {
            let Some((from, to, chunk)) = self
                .view
                .playback()
                .and_then(|p| p.stock_wanted().map(|(f, t)| (f, t, p.chunk)))
            else {
                return;
            };
            let mut params = self.sim_params();
            params["from"] = json!(from);
            params["to"] = json!(to);
            if timed && from < to {
                params["max_steps"] = json!(chunk);
            }
            let t0 = self.work_seconds();
            let result = match (timed, start, t0) {
                (true, Some(start), Some(t0)) => {
                    let wait = (STOCK_BUDGET - (t0 - start)).max(0.0);
                    let reach = if from < to {
                        to.min(from.saturating_add(chunk))
                    } else {
                        to
                    };
                    match self.advance_beside(params, wait, from, reach, t0) {
                        Some(r) => r,
                        None => return,
                    }
                }
                _ => self.call("sim.advance", params),
            };
            let now = self.work_seconds();
            let Some(p) = self.view.playback_mut() else {
                return;
            };
            let Ok(ran) = p.take_stock(result) else {
                return;
            };
            if let (true, Some(t0), Some(start), Some(now)) = (timed, t0, start, now) {
                p.tune_chunk(ran, now - t0);
                if now - start >= STOCK_BUDGET {
                    return;
                }
            }
        }
    }

    /// Starts `sim.advance` with `params` (the stock from step `from` to step `reach` at most),
    /// waiting `wait` seconds for it: its result when it came in time; `None` when it runs on
    /// beside the frames, the playback knowing it ([`crate::view3d::playback::Advancing`]).
    fn advance_beside(
        &mut self,
        params: Value,
        wait: f64,
        from: usize,
        reach: usize,
        since: f64,
    ) -> Option<Result<Value, pathcraft_engine::CommandError>> {
        if let Some(e) = self.refusal("sim.advance") {
            let result = Err(e);
            self.record("sim.advance", params, &result);
            return Some(result);
        }
        match self
            .dispatch
            .start_background("sim.advance", params.clone(), wait)
        {
            Started::Done(result) => {
                self.record("sim.advance", params, &result);
                Some(result)
            }
            Started::Running => {
                self.advance_params = Some(params);
                if let Some(p) = self.view.playback_mut() {
                    p.advancing = Some(Advancing {
                        from,
                        to: reach,
                        since,
                    });
                }
                None
            }
        }
    }

    /// Takes the result of a `sim.advance` call beside the frames, waiting for it with `block`.
    /// Returns whether none is under way any more. A result for a stock the playback no longer
    /// shows (it was closed, or moved to another step) is not applied.
    pub(crate) fn take_advance(&mut self, block: bool) -> bool {
        if self.advance_params.is_none() {
            return true;
        }
        let Some(result) = self.dispatch.poll_background(block) else {
            return false;
        };
        let params = self.advance_params.take().unwrap_or(Value::Null);
        self.record("sim.advance", params, &result);
        let now = self.work_seconds();
        let Some(p) = self.view.playback_mut() else {
            return true;
        };
        let Some(a) = p.advancing.take() else {
            return true;
        };
        if p.stock.at != a.from {
            return true;
        }
        if let (Ok(ran), Some(now)) = (p.take_stock(result), now) {
            p.tune_chunk(ran, now - a.since);
        }
        self.repaint = true;
        true
    }

    /// The front end's work clock, s.
    fn work_seconds(&self) -> Option<f64> {
        self.work_clock.as_deref().map(|c| c.seconds())
    }
}
