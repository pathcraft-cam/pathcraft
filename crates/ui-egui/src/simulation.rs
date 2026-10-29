//! Simulation playback in the shell (architecture §9.1, M2.6): runs `sim.stock` for the 3D
//! view's playback through the shell's `Dispatch`, so each request is in the Commands tab like
//! every action, and tells the G-code tab where playback is ([`Shell::current_line`]).

use crate::Shell;
use crate::view3d::ViewAction;
use crate::view3d::playback::PlaybackLine;
use crate::view3d::playback::VIEW_MAX_CELLS;
use serde_json::json;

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
    /// path, at the oracle's final stock.
    pub fn start_playback(&mut self) {
        let params = self.sim_params();
        let result = self.call("sim.stock", params);
        self.view.load_playback(result);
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
