//! What the 3D view shows of the selected setup's last calculation (architecture §9.1,
//! M2b.13, review findings M4 and V4), and *Locate* into its playback.
//!
//! * A calculation that failed leaves no preview in the session (`job.run` keeps the program
//!   before it), so the view never draws the toolpath `view.scene` returns for a setup whose
//!   last calculation failed: it is an older program's (V4). A program the oracle failed is
//!   drawn instead, dimmed, from the `sim.stock` result Calculate read after the failure, with
//!   a mark at each of its findings while the job is the one calculated.
//! * A toolpath shown while the job differs from the one calculated (the out-of-date marking
//!   of the calculations, [`Shell::calc_current`]) is drawn dimmed, and the canvas's note says
//!   to calculate (`crate::empty_state`, [`crate::empty_state::Next::OutOfDate`]).
//! * *Locate* on an oracle finding opens playback of the setup's program paused at the
//!   finding's step, with the tool shown: the step that runs the finding's line, or the last
//!   step for a finding of the whole program. A failing program plays from the result Calculate
//!   already has; a passing one as *Simulate* starts it (`sim.stock`). The stock at that step
//!   is asked for at once (`sim.advance`), so the stock shown is the oracle's at that step.

use crate::Shell;
use crate::findings::Finding;
use crate::findings::Level;
use crate::view3d::failed::FindingMark;
use crate::workspace::Selection;
use crate::workspace::SetupItem;
use pathcraft_engine::CommandError;
use serde_json::Value;

impl Shell {
    /// Takes `view.scene`'s result for the selected setup: without the toolpath when the
    /// setup's last calculation failed (that toolpath is an earlier program's), then the
    /// failing program, the findings' marks and whether what is drawn is out of date.
    pub(crate) fn load_scene(&mut self, mut result: Result<Value, CommandError>) {
        let failed = self
            .setup
            .as_ref()
            .and_then(|s| self.ws.calcs.get(s))
            .is_some_and(|c| c.outcome.is_err());
        if failed
            && let Ok(v) = &mut result
            && let Some(value) = v.get_mut("value").and_then(Value::as_object_mut)
        {
            value.remove("toolpath");
        }
        self.view.load(result);
        self.sync_view();
    }

    /// Hands the view what it shows of the selected setup's last calculation besides the scene.
    pub(crate) fn sync_view(&mut self) {
        self.sync_hidden();
        let Some(setup) = self.setup.clone() else {
            self.view.show_failed(None);
            self.view.set_marks(Vec::new());
            self.view.set_out_of_date(false);
            self.view.set_timeline_source(None);
            return;
        };
        let current = self.calc_current(&setup);
        let calc = self.ws.calcs.get(&setup);
        let failed = calc.and_then(|c| c.failed.clone());
        // The marks follow the Verify tab: the findings of the job as it was calculated.
        let marks = match calc {
            Some(c) if current && c.failed.is_some() => c
                .report
                .findings
                .iter()
                .filter(|f| f.level != Level::Info)
                .filter_map(|f| {
                    Some(FindingMark {
                        at: f.point?,
                        blocking: f.level == Level::Block,
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        let stale = calc.is_some() && !current;
        self.view.show_failed(failed);
        self.view.set_marks(marks);
        self.view.set_out_of_date(stale);
        self.view.set_timeline_source(self.timeline_source(&setup));
        // The legend's choice of the operations shown names them as the timeline does.
        let labels = self
            .ws
            .job
            .as_ref()
            .map(|j| {
                self.view
                    .operations()
                    .iter()
                    .map(|o| (o.op.clone(), legend_label(&j.job, &o.op)))
                    .collect()
            })
            .unwrap_or_default();
        self.view.set_op_labels(labels);
    }

    /// Hands the view what it hides (M2g.2), by a mask: the operations hidden with the eye on
    /// their row or a group's above it and those not in the program (M2d.4), the parts hidden
    /// with theirs (all of them with the Parts group's), and the active setup's stock with its
    /// own or a group's.
    pub(crate) fn sync_hidden(&mut self) {
        let mut off: Vec<String> = self
            .ws
            .job
            .as_ref()
            .map(|j| {
                (0..j.setups().len())
                    .flat_map(|s| j.ops(s))
                    .filter(|o| o["enabled"] == false)
                    .filter_map(|o| o["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let ops: Vec<String> = self
            .ws
            .job
            .as_ref()
            .map(|j| {
                (0..j.setups().len())
                    .flat_map(|s| j.ops(s))
                    .filter_map(|o| o["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let eye: Vec<String> = ops
            .into_iter()
            .filter(|o| !off.contains(o) && !self.eye_shows(&Selection::Op(o.clone())))
            .collect();
        off.extend(eye);
        self.view.set_ops_hidden(off);
        self.view
            .set_parts_hidden(self.ws.hidden_parts.iter().cloned().collect());
        // The parts the setup shown does not use (M2l.17): none of its operations, its stock
        // or its verify_part names them. A setup that names none uses every part.
        let dimmed = self.unused_parts();
        self.view.set_parts_dimmed(dimmed);
        let parts = self.eye_shows(&Selection::Parts);
        let stock = self
            .setup
            .as_ref()
            .is_none_or(|s| self.eye_shows(&Selection::SetupItem(s.clone(), SetupItem::Stock)));
        self.view.set_shown(parts, stock);
        // The move classes hidden by the colour key (M2i.2).
        for c in pathcraft_engine::preview::MoveClass::ALL {
            let hidden = self.ws.hidden_rows.contains(&crate::basics::class_key(c));
            self.view.set_hidden(c, hidden);
        }
    }

    /// *Locate* into playback: opens the selected setup's program paused at the step of oracle
    /// finding `f` with the tool shown, and asks for the oracle's stocks there. Returns whether
    /// a playback shows the finding's step.
    pub(crate) fn play_to_finding(&mut self, f: &Finding) -> bool {
        let Some(setup) = self.setup.clone() else {
            return false;
        };
        if !f.oracle || !(f.gcode.is_some() || f.point.is_some()) {
            return false;
        }
        let open = self.view.playback().is_some_and(|p| p.data.setup == setup);
        if !open {
            if self.view.failed().is_some() {
                if !self.view.play_failed() {
                    return false;
                }
            } else if self.view.has_path() {
                // The seek follows once the playback is open (it may open in a later frame).
                self.start_playback_then(Some(f.clone()));
                return self.busy() || self.view.playback().is_some();
            } else {
                return false;
            }
        }
        self.seek_to_finding(f)
    }

    /// Seeks the open playback to finding `f`'s step, the stock there at once; false without
    /// a playback.
    pub(crate) fn seek_to_finding(&mut self, f: &Finding) -> bool {
        let Some(p) = self.view.playback() else {
            return false;
        };
        let k = match f.gcode {
            Some(g) => p.data.step_of_line(g.file, g.line),
            // A finding of the whole program (material left after it): the final stock.
            None => p.data.steps(),
        };
        self.view.seek_playback(k);
        // The G-code tab follows the step now; a finding's own line, set after this, stays.
        self.follow_playback();
        // The stock at the finding's step, at once.
        self.sync_stock(false);
        self.view.playback_settle();
        true
    }
}

/// Operation `id` as the 3D view's legend names it: as the timeline does (`finish · Raster
/// finishing`), and with the slope range it is limited to (M2g.8, `finish · Raster finishing
/// · flatter than 45°`).
pub(crate) fn legend_label(job: &Value, id: &str) -> String {
    let label = crate::simulation::op_label(job, id);
    let op = job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["operations"].as_array().into_iter().flatten())
        .find(|o| o["id"] == id);
    match op.and_then(crate::labels::slope_range) {
        Some(range) => format!("{label} · {range}"),
        None => label,
    }
}
