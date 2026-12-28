//! The stock by its size (M2c.3, the owner's UI review 2, point 3): the setup's stock editor
//! takes a box stock as its X, Y and Z sizes and where the part sits in it, and never shows
//! the corners (`min`, `max`) the job format stores. This module is the arithmetic between
//! the two and where the part's box comes from; the form draws the fields
//! ([`crate::form::Kind::SizedBox`]). The job format is unchanged (D27): the editor still
//! writes `box { min, max }` in the job frame.
//!
//! **Placement.** Along each axis of the job frame (the frame the box is given in) the part
//! sits at the stock's low side, in its middle or at its high side: left, centred or right
//! in X, front, centred or back in Y, bottom, centred or top in Z, the words of the origin
//! corner picker. The default of a new stock has the part centred in X and Y, its top on the
//! stock's top. A
//! stock whose box is none of these along an axis is *custom* there; it keeps its low side
//! when its size changes, as an axis does when the job has no part (a new stock then starts
//! at the job frame's zero). An axis whose size and placement the user leaves as loaded keeps
//! the job's numbers exactly, so an existing box that matches no placement stays put.
//!
//! **The part's box** is the box of the parts the setup uses (its operations' parts, the part
//! its stock was made from, its verification part; every part when it names none, as for a
//! new setup: [`crate::placement::used_parts`]), in the job frame. It comes from the 3D
//! view's last scene, whatever setup it shows: each part's `f64` box there
//! ([`crate::view3d::scene::part_bboxes`]) plus where that scene's frame has its zero in the
//! job frame. The scene's frame is the job frame moved, never turned: a scene whose setup has
//! a turned orientation gives no box (golden rule 7: the axes are never assumed to agree).
//! While the view is being updated, failed or shows no parts, the box is not known: a
//! placement that needs it is an error on its field, and nothing is sent.
//!
//! **While it is edited** the 3D view outlines the box the fields give, dashed, until it is
//! applied (M2l.5); the box the job holds stays drawn as it is.
//!
//! **Precision.** A worked-out side is rounded to [`GRID`] (1e-6 mm), so the job file reads as
//! typed; a loaded box matches a placement within [`MATCH`].
//!
//! Source: none; the arithmetic of an interval of a given length placed against another
//! interval.

use crate::Shell;
use crate::placement;
use crate::status_bar;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use serde_json::Value;

/// The grid a worked-out side of the stock is rounded to, mm.
pub const GRID: f64 = 1e-6;

/// The decimals of the [`GRID`].
pub const GRID_DECIMALS: usize = 6;

/// How close a loaded box must lie to a placement to be shown as it, mm (ten grid steps).
pub const MATCH: f64 = 1e-5;

/// What the stock is placed against.
#[derive(Debug, Clone, PartialEq)]
pub enum Around {
    /// The box of the parts the setup uses, in the job frame.
    Part(Bounds),
    /// The job has no part: nothing to place the stock against.
    NoPart,
    /// The parts' box is not known now, and why.
    Unknown(String),
}

/// Where the part sits in the stock along one axis of the job frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// The part's low side on the stock's low side (left, front, bottom).
    Min,
    /// The part's middle on the stock's middle.
    Centre,
    /// The part's high side on the stock's high side (right, back, top).
    Max,
    /// None of these: the stock keeps its low side.
    Custom,
}

/// The default placement of a new stock: the part centred in X and Y, its top on the stock's
/// top.
pub const DEFAULT: [At; 3] = [At::Centre, At::Centre, At::Max];

/// The accessibility labels of the placement's three choices.
pub const LABELS: [&str; 3] = ["Part in stock X", "Part in stock Y", "Part in stock Z"];

impl At {
    /// The name kept in the form's state.
    pub fn name(self) -> &'static str {
        match self {
            At::Min => "min",
            At::Centre => "centre",
            At::Max => "max",
            At::Custom => "custom",
        }
    }

    pub fn from_name(s: &str) -> Option<At> {
        [At::Min, At::Centre, At::Max, At::Custom]
            .into_iter()
            .find(|a| a.name() == s)
    }

    /// The choices of `axis` (0 X, 1 Y, 2 Z) as they are offered: low side first in X and Y
    /// (left, front), the top first in Z.
    pub fn choices(axis: usize) -> [At; 3] {
        if axis == 2 {
            [At::Max, At::Centre, At::Min]
        } else {
            [At::Min, At::Centre, At::Max]
        }
    }

    /// The words shown for this choice of `axis`.
    pub fn words(self, axis: usize) -> &'static str {
        match (self, axis) {
            (At::Min, 0) => "Left side",
            (At::Max, 0) => "Right side",
            (At::Min, 1) => "Front side",
            (At::Max, 1) => "Back side",
            (At::Min, _) => "Bottom face",
            (At::Max, _) => "Top face",
            (At::Centre, _) => "Centred",
            (At::Custom, _) => "Custom (stays where it is)",
        }
    }
}

/// `x` on the [`GRID`], never `-0`.
fn round(x: f64) -> f64 {
    let r = (x / GRID).round() * GRID;
    if r == 0.0 { 0.0 } else { r }
}

/// The stock's sides `(low, high)` along an axis: `size` long, placed by `at` against the
/// part's sides `part` there; `keep` is the low side a custom placement keeps. Each side is on
/// the [`GRID`]. A size not above 0 gives a high side not above the low one, which the job's
/// validator reports.
pub fn span(size: f64, at: At, part: (f64, f64), keep: f64) -> (f64, f64) {
    let (lo, hi) = match at {
        At::Min => (part.0, part.0 + size),
        At::Max => (part.1 - size, part.1),
        At::Centre => {
            let c = (part.0 + part.1) / 2.0;
            (c - size / 2.0, c + size / 2.0)
        }
        At::Custom => (keep, keep + size),
    };
    (round(lo), round(hi))
}

/// Where the stock's sides `stock` have the part's `part` along `axis`: the first of the
/// placements that matches within [`MATCH`], the default one first (a part as long as the
/// stock matches all three); [`At::Custom`] when none does.
pub fn placement_of(stock: (f64, f64), part: (f64, f64), axis: usize) -> At {
    let default = DEFAULT.get(axis).copied().unwrap_or(At::Centre);
    let mut order = vec![default];
    order.extend(At::choices(axis).into_iter().filter(|a| *a != default));
    let size = stock.1 - stock.0;
    order
        .into_iter()
        .find(|&a| {
            let (lo, hi) = span(size, a, part, stock.0);
            (lo - stock.0).abs() <= MATCH && (hi - stock.1).abs() <= MATCH
        })
        .unwrap_or(At::Custom)
}

/// A size as shown in its field: on the [`GRID`], in the shortest form that reads back.
pub fn size_text(d: f64) -> String {
    let r = round(d);
    if r.fract() == 0.0 && r.abs() < 1e15 {
        format!("{r:.0}")
    } else {
        r.to_string()
    }
}

/// The corners of a box value `{min, max}` as numbers, `None` when either is missing or not
/// three finite numbers.
pub fn corners(b: Option<&Value>) -> Option<([f64; 3], [f64; 3])> {
    let b = b?;
    let p = |k: &str| -> Option<[f64; 3]> {
        let a = b.get(k)?.as_array().filter(|a| a.len() == 3)?;
        let mut out = [0.0; 3];
        for (o, x) in out.iter_mut().zip(a) {
            *o = x.as_f64().filter(|x| x.is_finite())?;
        }
        Some(out)
    };
    Some((p("min")?, p("max")?))
}

/// What the line under the placement says about the part's box.
pub fn around_text(around: &Around, u: crate::units::Units) -> String {
    match around {
        Around::Part(b) => format!(
            "Placed against the part's box, {}",
            status_bar::box_text_in(b, u)
        ),
        Around::NoPart => "No part in the job: the stock keeps its front left bottom corner (a \
                           new stock starts at the job frame's zero)"
            .to_owned(),
        Around::Unknown(why) => format!("The part's box is not known: {why}"),
    }
}

impl Shell {
    /// What the stock of `setup` (a new setup: `None`) is placed against: the box of the
    /// parts it uses in the job frame, from the 3D view's last scene ([module docs](self)).
    pub(crate) fn stock_around(&self, setup: Option<&Value>) -> Around {
        let Some(j) = &self.ws.job else {
            return Around::Unknown("no job is open".to_owned());
        };
        let all = j.ids("parts");
        if all.is_empty() {
            return Around::NoPart;
        }
        let used = setup.and_then(placement::used_parts).unwrap_or(all);
        if self.view_stale {
            return Around::Unknown("the 3D view is being updated".to_owned());
        }
        let l = match self.view.state() {
            ViewState::Ready(l) => l,
            ViewState::Failed(_) => {
                return Around::Unknown(
                    "the 3D view could not show the job (see its message)".to_owned(),
                );
            }
            _ => return Around::Unknown("the 3D view shows no part yet".to_owned()),
        };
        let origin = match self.scene_origin() {
            Ok(o) => o,
            Err(why) => return Around::Unknown(why),
        };
        let boxes = match &l.boxes {
            Ok(b) => b,
            Err(e) => return Around::Unknown(format!("the 3D view's scene: {e}")),
        };
        let mut out: Option<Bounds> = None;
        for id in &used {
            let Some((_, b)) = boxes.iter().find(|(p, _)| p == id) else {
                return Around::Unknown(format!("the 3D view has no box for part {id}"));
            };
            let b = Bounds {
                min: [0, 1, 2].map(|k| b.min[k] + origin[k]),
                max: [0, 1, 2].map(|k| b.max[k] + origin[k]),
            };
            out = Some(match out {
                Some(o) => o.union(b),
                None => b,
            });
        }
        match out {
            Some(b) => Around::Part(b),
            None => Around::NoPart,
        }
    }

    /// Where the job frame's zero lies in the 3D view's scene: the scene's frame is the job
    /// frame, or the workpiece frame of a setup that is not turned. Why not, when neither.
    pub(crate) fn scene_origin(&self) -> Result<[f64; 3], String> {
        let Some(j) = &self.ws.job else {
            return Err("no job is open".to_owned());
        };
        let ViewState::Ready(l) = self.view.state() else {
            return Err("the 3D view shows no part yet".to_owned());
        };
        let origin = match (l.frame, l.wcs_origin) {
            (Frame::Job, _) => [0.0; 3],
            // The part turned to an operation's index angle (M6.16): not where it is placed.
            (Frame::Operation, _) => {
                return Err(
                    "the 3D view shows the part turned to an operation's index angle".to_owned(),
                );
            }
            (Frame::Workpiece, Some(o)) => o,
            (Frame::Workpiece, None) => {
                return Err("the 3D view's scene does not say where its frame lies".to_owned());
            }
        };
        if l.frame == Frame::Workpiece {
            let turned = j
                .setup_index(&l.setup)
                .and_then(|i| j.setups().get(i))
                .map(placement::orientation_of);
            match turned {
                Some(Ok(r)) if r == ROT_IDENTITY => {}
                _ => {
                    return Err(
                        "the 3D view shows a workpiece frame that is turned against the job \
                         frame"
                            .to_owned(),
                    );
                }
            }
        }
        Ok(origin)
    }

    /// Draws the stock box of setup form `key` as it is edited in the 3D view (M2l.5): the box
    /// its fields give now, in the scene's frame, while it differs from the box the form was
    /// loaded with. Nothing while the fields give no box or the scene's frame is not the job
    /// frame moved.
    pub(crate) fn show_draft_stock(&mut self, key: &str, fields: &[crate::form::Field]) {
        let draft = self.draft_stock(key, fields);
        self.view.set_draft_stock(draft);
    }

    fn draft_stock(&self, key: &str, fields: &[crate::form::Field]) -> Option<Bounds> {
        const BOX: &str = "/stock/shape/box";
        let mut form = self.ws.forms.get(key)?.clone();
        let built = form.build_all(fields);
        let shown = built.pointer(BOX);
        if shown == form.source.pointer(BOX) {
            return None;
        }
        let (lo, hi) = corners(shown)?;
        let o = self.scene_origin().ok()?;
        Some(Bounds {
            min: [0, 1, 2].map(|k| lo[k] - o[k]),
            max: [0, 1, 2].map(|k| hi[k] - o[k]),
        })
    }
}

/// A setup's orientation when it is not turned.
const ROT_IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[cfg(test)]
mod tests;
