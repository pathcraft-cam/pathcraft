//! The Geometry tab's *Arrange* group (M2e.6): the selected part turned a quarter turn about
//! X, Y or Z, mirrored in X or Y, *Lay flat*, the mode in which a click on a facet of the part's
//! convex hull that it rests on turns that facet down (`crate::lay_flat`), and *Move / turn*, the mode in which handles in the
//! 3D view move and turn it (`crate::move_turn`, M2e.7). Each change is one `part.transform`
//! (`crate::actions`), one undo step. Its *Align* (M2h.9) only opens the part's inspector at
//! *Align with stock* (`crate::align`). The transform belongs to the job, so the part moves in
//! every setup.
//!
//! **Frames (rule 7).** The steps are given in the selected setup's workpiece frame
//! (`part.transform`'s `setup`): "about Z" is about the frame's Z, whatever the job frame calls
//! up. A job without a setup has no workpiece frame; its steps are in the job frame, as its 3D
//! view is. A turn and a mirror keep the part's centre (the centre of its box) where it is, the
//! command's default.
//!
//! **Exactness.** A quarter turn about a frame axis and a mirror in a frame plane are exact
//! matrices in the engine (`pathcraft_engine::transform`); the shell sends the step, never a
//! matrix, so it does no arithmetic of its own.
//!
//! **Disabled, with the reason.** Each button says why it cannot run: no job, no part selected
//! (in the job tree or the 3D view), the part's editor holding values not applied (the step
//! would replace them), or a drawing that cannot take the step. The last is the engine's own
//! rule, `pathcraft_engine::commands::part::drawing_refusal`, asked with the step the button
//! would send, so the button and the command agree: a drawing turns about Z and mirrors in its
//! plane, never tilts. *Lay flat* needs faces to click, which a drawing has none of, and the
//! part drawn in the 3D view. While *Move / turn* is on, the other buttons wait for its *Done*
//! or *Cancel*: its steps were worked out from where the part is.

use crate::Shell;
use crate::workspace::Selection;
use pathcraft_engine::commands::part::Step;
use serde_json::Value;
use serde_json::json;

/// The buttons, as the ribbon and the accessibility tree name them.
pub const TURN_X: &str = "Turn 90° about X";
pub const TURN_Y: &str = "Turn 90° about Y";
pub const TURN_Z: &str = "Turn 90° about Z";
pub const MIRROR_X: &str = "Mirror in X";
pub const MIRROR_Y: &str = "Mirror in Y";
pub const LAY_FLAT: &str = "Lay flat";

/// The buttons that run one step at once, in the order the group shows them.
pub const STEPS: [&str; 5] = [TURN_X, TURN_Y, TURN_Z, MIRROR_X, MIRROR_Y];

/// The `part.transform` step a button sends: a quarter turn counter-clockwise looking against
/// the axis (the right-hand rule), or a mirror in the plane normal to the axis, both about the
/// part's centre.
pub fn step(label: &str) -> Option<Value> {
    Some(match label {
        TURN_X => json!({ "turn": { "axis": "x", "degrees": 90 } }),
        TURN_Y => json!({ "turn": { "axis": "y", "degrees": 90 } }),
        TURN_Z => json!({ "turn": { "axis": "z", "degrees": 90 } }),
        MIRROR_X => json!({ "mirror": { "axis": "x" } }),
        MIRROR_Y => json!({ "mirror": { "axis": "y" } }),
        _ => return None,
    })
}

/// What a button does, in plain words, for its tooltip.
pub fn what(label: &str) -> Option<&'static str> {
    Some(match label {
        TURN_X => {
            "Turns the selected part a quarter turn about the workpiece frame's X axis (as \
             the 3D view shows it), through its centre (counter-clockwise looking from +X)"
        }
        TURN_Y => {
            "Turns the selected part a quarter turn about the workpiece frame's Y axis (as \
             the 3D view shows it), through its centre (counter-clockwise looking from +Y)"
        }
        TURN_Z => {
            "Turns the selected part a quarter turn about the workpiece frame's Z axis (as \
             the 3D view shows it), through its centre (counter-clockwise seen from above)"
        }
        MIRROR_X => {
            "Mirrors the selected part in X (left becomes right) in the workpiece \
             frame the 3D view shows, about its centre"
        }
        MIRROR_Y => {
            "Mirrors the selected part in Y (front becomes back) in the workpiece \
             frame the 3D view shows, about its centre"
        }
        LAY_FLAT => {
            "Starts a mode in the 3D view: click a face of the selected part, and the part \
             turns so that face points down (−Z of the workpiece frame the 3D view shows) and \
             lies flat. Escape cancels"
        }
        crate::move_turn::MOVE_TURN => {
            "Starts a mode in the 3D view: drag the arrows on the selected part to move it \
             along the workpiece frame's X, Y and Z, the rings to turn it about them, snapping \
             to the grid, the stock's sides and centre and 15°; Done applies it as one change. \
             Escape cancels"
        }
        _ => return None,
    })
}

/// The part the group works on and the frame of its steps.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub part: String,
    /// The setup whose workpiece frame the steps are in; `None`: the job frame (no setup).
    pub setup: Option<String>,
    pub drawing: bool,
    /// The part's transform and the frame's rotation from the job frame, for the engine's rule
    /// on drawings.
    pub(crate) transform: [[f64; 4]; 3],
    rotation: [[f64; 3]; 3],
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

impl Target {
    /// Why the drawing cannot take the `part.transform` step `step`, in the engine's words
    /// (`pathcraft_engine::commands::part::drawing_refusal`); `None` for a solid and for a step
    /// a drawing takes.
    pub(crate) fn refusal(&self, step: &Value) -> Option<String> {
        if !self.drawing {
            return None;
        }
        let parsed: Step = match serde_json::from_value(step.clone()) {
            Ok(s) => s,
            Err(e) => return Some(e.to_string()),
        };
        pathcraft_engine::commands::part::drawing_refusal(
            &self.part,
            &self.transform,
            &self.rotation,
            &parsed,
        )
        .map(|why| capital(&why))
    }
}

impl Shell {
    /// The selected part and the frame its steps are given in, or why the group cannot run.
    pub(crate) fn arrange_target(&self) -> Result<Target, String> {
        let j = self.ws.job.as_ref().ok_or("Open a job first")?;
        let Selection::Part(id) = &self.ws.selection else {
            return Err("Select a part first, in the job tree or the 3D view".to_owned());
        };
        let i = j
            .position("parts", id)
            .ok_or("Select a part first, in the job tree or the 3D view")?;
        let part = &j.job["parts"][i];
        let dirty = self
            .ws
            .forms
            .get(&format!("part:{id}"))
            .is_some_and(|f| f.source == self.part_view(part) && f.changed());
        if dirty {
            return Err("Apply the part's changed fields first (Apply part)".to_owned());
        }
        let transform = crate::placement::transform_of(part)?;
        let (setup, rotation) = match &self.setup {
            Some(s) => {
                let v = j
                    .setup_index(s)
                    .and_then(|k| j.setups().get(k))
                    .ok_or("Select a setup in the job tree first")?;
                (Some(s.clone()), crate::placement::orientation_of(v)?)
            }
            None => (None, pathcraft_engine::transform::MAT_IDENTITY),
        };
        let drawing = part["source"]["format"]
            .as_str()
            .is_some_and(|f| matches!(f, "dxf" | "svg"));
        Ok(Target {
            part: id.clone(),
            setup,
            drawing,
            transform,
            rotation,
        })
    }

    /// Why the Arrange button `label` cannot run now; `Ok` with the part when it can.
    pub(crate) fn arrange_why_not(&self, label: &str) -> Result<Target, String> {
        let t = self.arrange_target()?;
        if self.move_turn_mode().is_some() {
            return Err(
                "Moving now: Done or Cancel in the 3D view first (the move was worked out from \
                 where the part is)"
                    .to_owned(),
            );
        }
        if label == LAY_FLAT {
            if t.drawing {
                return Err(format!(
                    "Part {} is a 2D drawing: it lies in its plane and has no faces to lay down",
                    t.part
                ));
            }
            if self.lay_flat_mode().is_some() {
                return Err(
                    "Laying flat now: click a face of the part in the 3D view, or Escape"
                        .to_owned(),
                );
            }
            let shown = self
                .view
                .pick_scene()
                .is_some_and(|s| s.solid_mesh(&t.part).is_some());
            if !shown {
                return Err(format!("The 3D view does not show part {} yet", t.part));
            }
            return Ok(t);
        }
        let step = step(label).ok_or("No such button")?;
        if let Some(why) = t.refusal(&step) {
            return Err(why);
        }
        Ok(t)
    }

    /// The Arrange button `label` clicked: its step, one `part.transform`.
    pub(crate) fn arrange(&mut self, label: &str) {
        if label == crate::align::ALIGN {
            self.open_align();
            return;
        }
        if label == LAY_FLAT {
            self.start_lay_flat();
            return;
        }
        if label == crate::move_turn::MOVE_TURN {
            self.start_move_turn();
            return;
        }
        let (Ok(t), Some(step)) = (self.arrange_why_not(label), step(label)) else {
            return;
        };
        self.transform_part(&t, step);
    }

    /// One `part.transform` of `t`'s part by `step`, in `t`'s frame: one undo step. Its error
    /// goes to the Messages tab.
    pub(crate) fn transform_part(&mut self, t: &Target, step: Value) {
        self.transform_part_steps(t, vec![step]);
    }

    /// One `part.transform` of `t`'s part by `steps`, in order, in `t`'s frame: one undo step.
    /// Its error goes to the Messages tab.
    pub(crate) fn transform_part_steps(&mut self, t: &Target, steps: Vec<Value>) {
        self.begin(crate::messages::Scope::Edit(format!("part:{}", t.part)));
        let mut params = json!({ "part": t.part, "steps": steps });
        if let Some(s) = &t.setup {
            params["setup"] = json!(s);
        }
        self.edit("part.transform", params);
    }
}
