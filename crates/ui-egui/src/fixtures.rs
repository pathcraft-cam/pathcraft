//! A setup's fixtures in the 3D view (M2l.6): the boxes of the clamps, vise jaws and bolts the
//! setup's editor lists under *Fixtures* (the job format's `fixtures`, unchanged), outlined
//! with their names on the scene of their setup. A fixture's box is given in the job frame, the
//! stock box's coordinates (architecture §3), and the scene is the setup's workpiece frame: the
//! box is drawn moved by the work origin, as the engine, linking and the oracle place it, and
//! not at all where the scene's frame is not the job frame moved (a turned setup, an
//! operation's index angle). A machine-frame fixture is placed through the machine's work
//! offset, which the view does not know, so it is listed and verified but not drawn. While the setup's editor is open the view draws the fixtures as its
//! fields give them, else as the job holds them.
//!
//! Source: none; the job format's fixture boxes (architecture §3, setups) drawn as outlines.

use crate::Shell;
use crate::stock_size;
use crate::view3d::ViewNotice;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use serde_json::Value;

/// The workpiece-frame fixture boxes of setup value `setup`, named, in the scene's frame: the
/// job-frame boxes moved by `-origin` (the job frame's zero in the scene is `origin`, as
/// [`Shell::scene_origin`] gives it). A fixture whose box does not read (an edit under way) is
/// left out of the drawing, never out of the job.
pub(crate) fn boxes(setup: &Value, origin: [f64; 3]) -> Vec<ViewNotice> {
    let Some(list) = setup.get("fixtures").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter(|f| {
            f.get("frame")
                .and_then(Value::as_str)
                .is_none_or(|fr| fr == "workpiece")
        })
        .filter_map(|f| {
            let (a, b) = stock_size::corners(f.pointer("/shape/box"))?;
            let name = f.get("name").and_then(Value::as_str).unwrap_or_default();
            Some(ViewNotice {
                bounds: Bounds {
                    min: [0, 1, 2].map(|k| a[k].min(b[k]) - origin[k]),
                    max: [0, 1, 2].map(|k| a[k].max(b[k]) - origin[k]),
                },
                label: name.to_owned(),
            })
        })
        .collect()
}

impl Shell {
    /// Draws the fixtures of setup value `setup` (its id `id`) while the 3D view shows that
    /// setup in its workpiece frame, the job frame moved; else none.
    pub(crate) fn show_fixtures(&mut self, id: &str, setup: &Value) {
        let shows = matches!(
            self.view.state(),
            ViewState::Ready(l) if l.frame == Frame::Workpiece && l.setup == id
        );
        let shown = match self.scene_origin() {
            Ok(origin) if shows => boxes(setup, origin),
            _ => Vec::new(),
        };
        self.view.set_fixtures(shown);
    }

    /// Draws the fixtures of the setup the 3D view shows, as the job holds them.
    pub(crate) fn show_job_fixtures(&mut self) {
        let setup = match (&self.ws.job, self.view.state()) {
            (Some(j), ViewState::Ready(l)) => j
                .setup_index(&l.setup)
                .and_then(|i| j.setups().get(i))
                .map(|s| (l.setup.clone(), s.clone())),
            _ => None,
        };
        match setup {
            Some((id, s)) => self.show_fixtures(&id, &s),
            None => self.view.set_fixtures(Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests;
