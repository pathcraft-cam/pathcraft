//! Simulation playback in the shell (architecture §9.1, M2.6): runs `sim.stock` for the 3D
//! view's playback through the shell's `Dispatch`, so each request is in the Commands tab like
//! every action, and tells the G-code tab where playback is ([`Shell::current_line`]). It hands
//! the view what the playback's timeline shows of the calculation (M2b.22,
//! [`Shell::timeline_source`]).

use crate::Shell;
use crate::findings::Level;
use crate::view3d::ViewAction;
use crate::view3d::playback::PlaybackLine;
use crate::view3d::playback::VIEW_MAX_CELLS;
use crate::view3d::timeline::FindingLine;
use crate::view3d::timeline::OpLines;
use crate::view3d::timeline::TimelineSource;
use serde_json::Value;
use serde_json::json;

/// Operation `id` of `job` as the timeline names it: its id and kind in words
/// (`rough · Pocket`), after its name when it has one; the id alone when the job has no such
/// operation.
fn op_label(job: &Value, id: &str) -> String {
    let op = job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["operations"].as_array().into_iter().flatten())
        .find(|o| o["id"] == id);
    let Some(op) = op else {
        return id.to_owned();
    };
    let named = crate::labels::op_name(id, &crate::editors::op_kind(op));
    match op["name"].as_str().map(str::trim) {
        Some(name) if !name.is_empty() && name != id => format!("{name} · {named}"),
        _ => named,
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

    /// Runs what the 3D view asked for.
    pub(crate) fn view_action(&mut self, action: Option<ViewAction>) {
        match action {
            Some(ViewAction::Reload) => self.refresh_view(),
            Some(ViewAction::Simulate) => self.start_playback(),
            Some(ViewAction::SimStock(at)) => self.playback_stocks(&at),
            None => {}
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
    /// path, at step 0, the stock before the first move (M2b.22, review finding S1).
    pub fn start_playback(&mut self) {
        let mut params = self.sim_params();
        params["at"] = json!(0);
        let result = self.call("sim.stock", params);
        self.view.load_playback(result);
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
                    text: format!("{}: {}", crate::findings::kind_title(&f.code), f.display()),
                })
            })
            .collect();
        Some(TimelineSource {
            setup: setup.to_owned(),
            ops,
            findings,
        })
    }

    /// The oracle's stocks after each of `at` steps for the playback shown, in one
    /// `sim.stock` call (`at` the first, `at_many` the others), which the view keeps.
    pub fn playback_stocks(&mut self, at: &[usize]) {
        let Some((&first, rest)) = at.split_first() else {
            return;
        };
        let mut params = self.sim_params();
        params["at"] = json!(first);
        if !rest.is_empty() {
            params["at_many"] = json!(rest);
        }
        params["include_path"] = json!(false);
        let result = self.call("sim.stock", params);
        self.view.load_stocks(at, result);
    }
}
