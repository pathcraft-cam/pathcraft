//! *Align with stock* in the part's inspector (M2h.9, the owner, 2026-12-11): the selected part
//! moved so that its anchor (D87, `crate::anchor`) lies on the same of the 27 points of the
//! stock's box, as one `part.transform` with a `place` step: one undo step. The ribbon's
//! *Align* (the Geometry tab's *Arrange* group) opens the part's inspector at this button; it
//! runs nothing itself.
//!
//! The anchor's box point says where: its X and Y the stock's left, middle or right and front,
//! middle or back, its level the stock's bottom, half height or top. So an anchor at the top
//! of the part's centre puts the part centred on the stock's top, and the front left bottom
//! puts it in the stock's front left corner, on its bottom. A drawing is flat (its anchor
//! has no level): its plane goes onto the stock's top, where a drawing's work usually is. The
//! file zero is no point of the box, so with it the button says to choose one.
//!
//! **Frames (rule 7).** The stock's box is the 3D view's, in the selected setup's workpiece
//! frame, and the step is given in that frame (`part.transform`'s `setup`): "top" is the
//! frame's +Z side of the stock, whatever the job frame calls up. The anchor's place now is
//! worked out in the same frame (`R (p − o)`), only to say that the part is already there.

use crate::Shell;
use crate::anchor::box_point;
use crate::messages::code;
use crate::placement::Placing;
use crate::view3d::scene::Bounds;
use serde_json::json;

/// The ribbon's button that opens the selected part's inspector at the alignment.
pub const ALIGN: &str = "Align";

/// The inspector's button: the part's anchor onto the same point of the stock's box.
pub const ALIGN_WITH_STOCK: &str = "Align with stock";

/// What [`ALIGN`] does, for its tooltip.
pub const ALIGN_WHAT: &str = "Opens the selected part's inspector at Align with stock, which \
     puts the part's anchor on the same point of the stock's box";

/// The words for a box point, `[x, y, z]` as indices low to high: "front left bottom".
pub fn point_words(p: [usize; 3], drawing: bool) -> String {
    let y = ["front", "middle", "back"];
    let x = ["left", "middle", "right"];
    let z = ["bottom", "half height", "top"];
    let xy = match (p[0], p[1]) {
        (1, 1) => "centre".to_owned(),
        (1, j) => y.get(j).copied().unwrap_or("middle").to_owned(),
        (i, 1) => x.get(i).copied().unwrap_or("middle").to_owned(),
        (i, j) => format!(
            "{} {}",
            y.get(j).copied().unwrap_or("middle"),
            x.get(i).copied().unwrap_or("middle")
        ),
    };
    if drawing {
        format!("{xy}, on the top")
    } else {
        format!("{xy}, {}", z.get(p[2]).copied().unwrap_or("bottom"))
    }
}

/// The point of `stock` with the box point `p` (indices low to high per axis); a drawing's
/// level is the stock's top.
pub fn stock_point(stock: &Bounds, p: [usize; 3], drawing: bool) -> [f64; 3] {
    let along = |i: usize, k: usize| match k {
        0 => stock.min[i],
        2 => stock.max[i],
        _ => (stock.min[i] + stock.max[i]) / 2.0,
    };
    let z = if drawing { 2 } else { p[2] };
    [along(0, p[0]), along(1, p[1]), along(2, z)]
}

/// The part's anchor at `a` (its own frame) under `transform`, in the workpiece frame of
/// `placing`: `R (p − o)`; `None` when the scene does not say where the frame's zero is.
fn anchor_in_frame(transform: &[[f64; 4]; 3], a: [f64; 3], placing: &Placing) -> Option<[f64; 3]> {
    let p = pathcraft_engine::pose::position(transform, a);
    let o = placing.origin?;
    let r = &placing.orientation;
    let d = [0, 1, 2].map(|k| p[k] - o[k]);
    Some([0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * d[k]).sum::<f64>()))
}

/// What *Align with stock* would do: the part, its box point, and the point of the stock its
/// anchor goes to, in the selected setup's workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Aligning {
    pub target: crate::arrange::Target,
    pub at: [f64; 3],
    pub words: String,
    /// The anchor is already there (within `placement::SLACK`).
    pub there: bool,
}

impl Shell {
    /// What *Align with stock* would do for the selected part, or why it cannot run: the
    /// Arrange group's reasons (no job, no part selected, its fields not applied), *Move /
    /// turn* on, the stock not known (`Shell::placing`), then the anchor: file zero, or its
    /// point not read.
    pub(crate) fn align_target(&self) -> Result<Aligning, String> {
        let target = self.arrange_target()?;
        if self.move_turn_mode().is_some() {
            return Err(
                "Moving now: Done or Cancel in the 3D view first (the move was worked out from \
                 where the part is)"
                    .to_owned(),
            );
        }
        let placing = self.placing(&target.part)?;
        let j = self.ws.job.as_ref().ok_or("Open a job first")?;
        let part = j
            .position("parts", &target.part)
            .and_then(|i| j.job["parts"].get(i))
            .ok_or("Select a part first, in the job tree or the 3D view")?;
        let Some(p) = box_point(&part["anchor"]) else {
            return Err(
                "The anchor is the part's file zero, which is no point of its box: choose one \
                 in Anchor above (the same point of the stock's box is where it goes)"
                    .to_owned(),
            );
        };
        let a = match self.anchor_point(part) {
            Some(Ok(a)) => a,
            Some(Err(e)) => return Err(format!("Where the anchor is cannot be read: {e}")),
            None => return Err("Reading where the anchor is".to_owned()),
        };
        let at = stock_point(&placing.stock, p, target.drawing);
        if at.iter().any(|v| !v.is_finite()) {
            return Err("The stock's box is not a finite size".to_owned());
        }
        let there = anchor_in_frame(&target.transform, a, &placing).is_some_and(|now| {
            now.iter()
                .zip(at)
                .all(|(n, t)| (n - t).abs() <= crate::placement::SLACK)
        });
        let words = point_words(p, target.drawing);
        Ok(Aligning {
            target,
            at,
            words,
            there,
        })
    }

    /// The ribbon's *Align*: the selected part's inspector, open, its *Align with stock* taking
    /// the keyboard focus when next drawn. It runs nothing.
    pub(crate) fn open_align(&mut self) {
        let crate::workspace::Selection::Part(id) = &self.ws.selection else {
            return;
        };
        let id = id.clone();
        self.select(crate::workspace::Selection::Part(id));
        self.expand(crate::panels::Pane::Inspector);
        self.ws.focus_align = true;
    }

    /// Why the ribbon's *Align* cannot run now: no job, or no part selected.
    pub(crate) fn align_why_not(&self) -> Result<(), String> {
        let j = self.ws.job.as_ref().ok_or("Open a job first")?;
        match &self.ws.selection {
            crate::workspace::Selection::Part(id) if j.position("parts", id).is_some() => Ok(()),
            _ => Err("Select a part first, in the job tree or the 3D view".to_owned()),
        }
    }

    /// The part inspector's *Align with stock*: the button with what it does in its tooltip,
    /// disabled with the reason; a click is one `part.transform`, or a note that the part is
    /// already there.
    pub(crate) fn align_ui(&mut self, ui: &mut egui::Ui) {
        let aligning = self.align_target();
        let tip = match &aligning {
            Ok(a) => format!(
                "Moves the part so that its anchor lies on the stock's {} (the same point of the \
                 stock's box as the anchor's of the part's); one step to undo.\n{}",
                a.words,
                crate::actions::tooltip(ALIGN_WITH_STOCK).unwrap_or_default()
            ),
            Err(_) => "Moves the part so that its anchor lies on the same point of the stock's \
                       box; one step to undo."
                .to_owned(),
        };
        let r = ui.add_enabled(aligning.is_ok(), egui::Button::new(ALIGN_WITH_STOCK));
        let r = match &aligning {
            Ok(_) => r.on_hover_text(tip),
            Err(why) => r.on_disabled_hover_text(format!("{tip}\n{why}")),
        };
        if std::mem::take(&mut self.ws.focus_align) {
            r.scroll_to_me(Some(egui::Align::Center));
            if r.enabled() {
                r.request_focus();
            }
        }
        if r.clicked()
            && let Ok(a) = aligning
        {
            self.align(&a);
        }
    }

    /// *Align with stock* applied: one `part.transform` of a `place` step in the setup's
    /// workpiece frame, or a note that nothing changed.
    fn align(&mut self, a: &Aligning) {
        let id = a.target.part.clone();
        if a.there {
            self.begin(crate::messages::Scope::Edit(format!("part:{id}")));
            self.msgs.push(
                pathcraft_engine::Severity::Info,
                code::NOTHING_CHANGED,
                format!(
                    "Part {id}'s anchor is already on the stock's {}; no command was sent",
                    a.words
                ),
                None,
                None,
            );
            return;
        }
        let at = a.at.map(round);
        self.transform_part(&a.target, json!({ "place": { "at": at } }));
    }
}

/// `x` on the 0.0001 mm grid the transform is kept on, never `-0`.
fn round(x: f64) -> f64 {
    let r = (x * 1e4).round() / 1e4;
    if r == 0.0 { 0.0 } else { r }
}
