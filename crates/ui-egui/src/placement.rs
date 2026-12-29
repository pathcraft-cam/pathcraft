//! Placement (M2b.16, UX-9 of the UI review, D59): what placing a part on the selected setup's
//! stock needs ([`Shell::placing`], used by *Align with stock*, `crate::align`), and the
//! notices for a part outside its setup's stock and a stock larger than the machine's travel.
//! On a machine with a rotary axis the travel is its linear axes'; a setup that turns the part
//! on the axis (M6.14) is judged by the room the stock sweeps as it turns, about the axis through
//! the workpiece frame's zero (D63).
//!
//! Everything here is worked out from what the shell already has: the 3D view's scene of the
//! selected setup (`view.scene`: each part's box and the stock box in the setup's workpiece
//! frame, and where that frame's zero lies in the job frame), the open job (`job.get`) and the
//! machine library (`machine.list`, each linear axis with its travel). No command runs for a
//! notice.
//!
//! **Frames (rule 7).** The boxes are in the workpiece frame, whose axes are the setup's own:
//! "top" is the frame's +Z side of the stock, whatever the job frame calls up. A move worked
//! out there goes back to the job frame through the setup's orientation (`wcs.orientation`,
//! row-major from the job frame to the workpiece frame: a move `d` there is `Rᵀ d` in the job
//! frame), never assuming the two frames' axes agree. A drawing is flat: its top and bottom
//! are its plane; its depth comes from its operations.
//!
//! **Precision.** The scene's points are `f32`, so a box is good to about 1e-7 of its size,
//! and a drawing's arcs come as chords within the scene's tolerance (0.01 mm).

use crate::Shell;
use crate::messages::code;
use crate::units::Units;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use crate::view3d::scene::PartBox;
use pathcraft_engine::Location;
use serde_json::Value;

/// How far a part may lie past its stock, or a stock past the machine's travel, before a
/// notice says so, mm: room for the scene's `f32` points, not a machining tolerance.
pub const SLACK: f64 = 0.001;

/// A part's transform when the job gives none (the job format's identity; `pathcraft-job` is
/// only a dependency of the test harness, so its constant is not used here).
const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A setup's orientation when the job gives none (the identity rotation).
const ROT_IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// What placing a part on the stock needs, from the scene of the selected setup.
#[derive(Debug, Clone, PartialEq)]
pub struct Placing {
    pub setup: String,
    pub part: PartBox,
    pub stock: Bounds,
    /// The workpiece frame's zero in the job frame.
    pub origin: Option<[f64; 3]>,
    /// Row-major, from the job frame to the workpiece frame.
    pub orientation: [[f64; 3]; 3],
}

/// The transform of a part as `job.get` gives it (absent is the identity).
pub fn transform_of(part: &Value) -> Result<[[f64; 4]; 3], String> {
    match part.get("transform") {
        None | Some(Value::Null) => Ok(IDENTITY),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("the part's transform does not read: {e}")),
    }
}

/// The orientation of a setup as `job.get` gives it (absent is the identity).
pub fn orientation_of(setup: &Value) -> Result<[[f64; 3]; 3], String> {
    match setup["wcs"].get("orientation") {
        None | Some(Value::Null) => Ok(ROT_IDENTITY),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("the setup's orientation does not read: {e}")),
    }
}

/// One notice (D59): a warning in the Messages tab and an outline in the 3D view; the job
/// stays valid.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub code: &'static str,
    pub text: String,
    /// Where in the job it points (the part's transform, the setup's stock).
    pub pointer: String,
    /// The box the 3D view outlines, in the scene's frame, and its short label there.
    pub outline: Bounds,
    pub label: String,
}

/// The words for a side of the stock: X min is the left, Y min the front (the origin corner
/// picker's words), Z min the bottom.
fn side_word(axis: usize, max: bool) -> &'static str {
    match (axis, max) {
        (0, false) => "left side (X min)",
        (0, true) => "right side (X max)",
        (1, false) => "front (Y min)",
        (1, true) => "back (Y max)",
        (_, false) => "bottom (Z min)",
        (_, true) => "top (Z max)",
    }
}

/// A length for a notice: at most two decimals (M2b.11, 0.01 mm), no trailing zeros.
pub fn mm(x: f64) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// A length for a notice in `u` (M2c.5): two decimals in mm, four in inches, with the unit.
fn len(x: f64, u: Units) -> String {
    match u {
        Units::Mm => format!("{} mm", mm(x)),
        Units::Inch => u.len(x),
    }
}

/// Is `part` outside `stock` (beyond [`SLACK`])? The notice for it, if so.
pub fn part_outside(setup: &str, index: usize, part: &PartBox, stock: &Bounds) -> Option<Notice> {
    part_outside_in(setup, index, part, stock, Units::Mm)
}

/// [`part_outside`], its lengths in `u` (M2c.5).
pub fn part_outside_in(
    setup: &str,
    index: usize,
    part: &PartBox,
    stock: &Bounds,
    u: Units,
) -> Option<Notice> {
    let b = &part.bounds;
    let mut past: Vec<String> = Vec::new();
    let mut apart = false;
    for i in 0..3 {
        let below = stock.min[i] - b.min[i];
        let above = b.max[i] - stock.max[i];
        if b.max[i] < stock.min[i] - SLACK || b.min[i] > stock.max[i] + SLACK {
            apart = true;
        }
        if below > SLACK {
            past.push(format!(
                "{} past its {}",
                len(below, u),
                side_word(i, false)
            ));
        }
        if above > SLACK {
            past.push(format!("{} past its {}", len(above, u), side_word(i, true)));
        }
    }
    if past.is_empty() {
        return None;
    }
    let (text, label) = if apart {
        (
            format!(
                "Part {} lies outside the stock of setup {setup} ({})",
                part.id,
                past.join(", ")
            ),
            format!("{} outside the stock", part.id),
        )
    } else {
        (
            format!(
                "Part {} sticks out of the stock of setup {setup}: {}",
                part.id,
                past.join(", ")
            ),
            format!("{} partly outside the stock", part.id),
        )
    };
    Some(Notice {
        code: code::PART_OUTSIDE_STOCK,
        text,
        pointer: format!("/parts/{index}/transform"),
        outline: *b,
        label,
    })
}

/// One linear machine axis: its letter, direction (machine frame) and travel.
#[derive(Debug, Clone, PartialEq)]
pub struct Travel {
    pub name: String,
    pub dir: [f64; 3],
    pub min: f64,
    pub max: f64,
}

/// The linear axes of a machine as `machine.list` or an inline machine gives them (its rotary
/// axes move no linear travel); `None` when an axis lacks its kind, direction or travel.
pub fn travels(machine: &Value) -> Option<Vec<Travel>> {
    let axes = machine["axes"].as_array()?;
    let mut out = Vec::new();
    for a in axes {
        match a["kind"].as_str()? {
            "linear" => {}
            "rotary" => continue,
            _ => return None,
        }
        let dir: [f64; 3] = serde_json::from_value(a["dir"].clone()).ok()?;
        let (min, max) = (a["min"].as_f64()?, a["max"].as_f64()?);
        let len = dir.iter().map(|x| x * x).sum::<f64>().sqrt();
        if !(len > 0.0 && len.is_finite() && min.is_finite() && max.is_finite()) {
            return None;
        }
        out.push(Travel {
            name: a["name"].as_str().unwrap_or("?").to_owned(),
            dir: dir.map(|x| x / len),
            min,
            max,
        });
    }
    Some(out)
}

/// The unit direction of rotary axis `name` of a machine (machine frame), when it has one.
pub fn rotary_dir(machine: &Value, name: &str) -> Option<[f64; 3]> {
    let a = machine["axes"]
        .as_array()?
        .iter()
        .find(|a| a["kind"] == "rotary" && a["name"] == name)?;
    let dir: [f64; 3] = serde_json::from_value(a["dir"].clone()).ok()?;
    let len = dir.iter().map(|x| x * x).sum::<f64>().sqrt();
    (len > 0.0 && len.is_finite()).then(|| dir.map(|x| x / len))
}

/// The room the stock needs along unit direction `a` while it turns about the line through
/// the workpiece frame's zero along unit `d`: its length along `d` (the box projected on it)
/// times `|a·d|`, plus the diameter it sweeps (twice its farthest corner's distance from the
/// line) times the share of `a` across `d`. Exact for `a` along or across `d`, never less
/// than the room needed otherwise.
fn swept_extent(stock: &Bounds, d: [f64; 3], a: [f64; 3]) -> f64 {
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let size = [0, 1, 2].map(|i| stock.max[i] - stock.min[i]);
    let along: f64 = (0..3).map(|i| d[i].abs() * size[i]).sum();
    let mut reach = 0.0_f64;
    for k in 0..8 {
        let c = [0, 1, 2].map(|i| {
            if k & (1 << i) == 0 {
                stock.min[i]
            } else {
                stock.max[i]
            }
        });
        let t = dot(c, d);
        let r = [0, 1, 2].map(|i| c[i] - t * d[i]);
        reach = reach.max(dot(r, r).sqrt());
    }
    let ad = dot(a, d).abs().min(1.0);
    ad * along + (1.0 - ad * ad).max(0.0).sqrt() * 2.0 * reach
}

/// Is the stock larger than the machine's travel along one of its linear axes? The stock's
/// extent along an axis is its box projected on the axis's direction; the workpiece frame's
/// axes are the machine's at all rotary joints 0 with the identity orientation (the only one
/// the engine resolves yet, §3).
pub fn stock_over_travel(
    setup: (&str, usize),
    stock: &Bounds,
    machine: &str,
    axes: &[Travel],
) -> Option<Notice> {
    stock_over_travel_in(setup, stock, machine, axes, Units::Mm)
}

/// [`stock_over_travel`], its lengths in `u` (M2c.5).
pub fn stock_over_travel_in(
    setup: (&str, usize),
    stock: &Bounds,
    machine: &str,
    axes: &[Travel],
    u: Units,
) -> Option<Notice> {
    stock_over_travel_turning_in(setup, stock, machine, axes, None, u)
}

/// [`stock_over_travel_in`] for a setup whose part turns on rotary axis `turn` (its letter and
/// unit direction): the stock's extent along each linear axis is the room it sweeps
/// ([`swept_extent`]); the workpiece frame's axes are the machine's (rule 7: the axis is the
/// machine's own direction, never assumed to be X).
pub fn stock_over_travel_turning_in(
    setup: (&str, usize),
    stock: &Bounds,
    machine: &str,
    axes: &[Travel],
    turn: Option<(&str, [f64; 3])>,
    u: Units,
) -> Option<Notice> {
    let size = [0, 1, 2].map(|i| stock.max[i] - stock.min[i]);
    let n = |x: f64| match u {
        Units::Mm => mm(x),
        Units::Inch => u.num(x),
    };
    let over: Vec<String> = axes
        .iter()
        .filter_map(|a| {
            let extent: f64 = match turn {
                Some((_, d)) => swept_extent(stock, d, a.dir),
                None => (0..3).map(|i| a.dir[i].abs() * size[i]).sum(),
            };
            let travel = a.max - a.min;
            (extent > travel + SLACK).then(|| {
                format!(
                    "{} along {}, which travels {}",
                    len(extent, u),
                    a.name,
                    len(travel, u)
                )
            })
        })
        .collect();
    if over.is_empty() {
        return None;
    }
    let what = match turn {
        Some((joint, _)) => format!(", turning on {joint}, sweeps more than"),
        None => " is larger than".to_owned(),
    };
    Some(Notice {
        code: code::STOCK_OVER_TRAVEL,
        text: format!(
            "The stock of setup {} ({} × {} × {}){what} machine {machine} can travel: {}",
            setup.0,
            n(size[0]),
            n(size[1]),
            len(size[2], u),
            over.join("; ")
        ),
        pointer: format!("/setups/{}/stock/shape", setup.1),
        outline: *stock,
        label: "Stock larger than the machine's travel".to_owned(),
    })
}

/// The parts setup `s` uses: its operations' parts and the parts they work onto (a projected
/// laser line's or engraving's `onto`), the parts its nesting places, the part its origin is a
/// point of, the part its stock is made from and the one it is verified against; every part
/// when it names none yet.
pub fn used_parts(setup: &Value) -> Option<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    let mut add = |v: &Value| {
        if let Some(id) = v.as_str()
            && !ids.iter().any(|x| x == id)
        {
            ids.push(id.to_owned());
        }
    };
    for op in setup["operations"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
    {
        add(&op["geometry"]["part"]);
        // The part a projected operation works onto (M2l.17): the kind's `onto`.
        for kind in op["kind"].as_object().into_iter().flat_map(|k| k.values()) {
            add(&kind["onto"]["part"]);
        }
    }
    for instance in setup["nesting"]["instances"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
    {
        add(&instance["part"]);
    }
    add(&setup["wcs"]["origin"]["part_point"]["part"]);
    add(&setup["stock"]["shape"]["from_part"]["part"]);
    add(&setup["verify_part"]);
    (!ids.is_empty()).then_some(ids)
}

impl Shell {
    /// The parts of the 3D view's scene that the setup it shows does not use (M2l.17,
    /// [`used_parts`]), by id: drawn dimmed. None for a scene without a setup, or a setup that
    /// names no part (it uses them all).
    pub(crate) fn unused_parts(&self) -> Vec<String> {
        let (Some(j), ViewState::Ready(l)) = (&self.ws.job, self.view.state()) else {
            return Vec::new();
        };
        if l.frame == Frame::Job {
            return Vec::new();
        }
        let Some(used) = j
            .setup_index(&l.setup)
            .and_then(|i| j.setups().get(i))
            .and_then(used_parts)
        else {
            return Vec::new();
        };
        l.parts
            .iter()
            .filter(|p| !used.contains(&p.id))
            .map(|p| p.id.clone())
            .collect()
    }

    /// What placing part `id` on the selected setup's stock needs, or why it cannot be done.
    pub(crate) fn placing(&self, id: &str) -> Result<Placing, String> {
        let j = self.ws.job.as_ref().ok_or("no job is open")?;
        let setup = self
            .setup
            .clone()
            .ok_or("Choose the stock and origin first: a part is placed on the stock")?;
        let s = j
            .setup_index(&setup)
            .and_then(|i| j.setups().get(i))
            .ok_or("Choose the stock and origin first: a part is placed on the stock")?;
        // The setup is named once there are two (M2c.10).
        let of = self.of_setup(&setup);
        if s["stock"]["shape"]["from_part"]["part"] == id {
            return Err(format!(
                "The stock{of} is this part's box, so it moves with the part"
            ));
        }
        if self.view_stale || self.view_setup.as_deref() != Some(setup.as_str()) {
            return Err("The 3D view is being updated".to_owned());
        }
        let l = match self.view.state() {
            ViewState::Ready(l) if l.setup == setup && l.frame == Frame::Workpiece => l,
            ViewState::Failed(_) => {
                return Err(
                    "The 3D view could not show the stock (see its message), so where it is \
                     is not known"
                        .to_owned(),
                );
            }
            _ => return Err(format!("The 3D view does not show the stock{of}")),
        };
        let stock = l
            .stock
            .ok_or_else(|| format!("The 3D view has no stock{of}"))?;
        let part = l
            .parts
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| format!("The 3D view has no geometry for part {id}"))?;
        Ok(Placing {
            orientation: orientation_of(s)?,
            setup,
            part,
            stock,
            origin: l.wcs_origin,
        })
    }

    /// The notices of the selected setup's scene (D59), worked out again whenever the 3D view
    /// loads: they go to the Messages tab as warnings and to the view as outlines, and go when
    /// their condition does.
    pub(crate) fn update_notices(&mut self) {
        let notices = self.notices_now();
        self.view.set_notices(
            notices
                .iter()
                .map(|n| crate::view3d::ViewNotice {
                    bounds: n.outline,
                    label: n.label.clone(),
                })
                .collect(),
        );
        self.msgs.set_notices(
            notices
                .into_iter()
                .map(|n| {
                    (
                        n.code,
                        n.text,
                        Location::Job {
                            pointer: n.pointer,
                            at: None,
                        },
                    )
                })
                .collect(),
        );
    }

    /// The notices that stand now.
    pub fn notices_now(&self) -> Vec<Notice> {
        let Some(j) = &self.ws.job else {
            return Vec::new();
        };
        let ViewState::Ready(l) = self.view.state() else {
            return Vec::new();
        };
        if l.frame != Frame::Workpiece {
            return Vec::new();
        }
        let (Some(stock), Some(si)) = (l.stock, j.setup_index(&l.setup)) else {
            return Vec::new();
        };
        let Some(setup) = j.setups().get(si) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let used = used_parts(setup);
        for p in &l.parts {
            if used.as_ref().is_some_and(|u| !u.contains(&p.id)) {
                continue;
            }
            let Some(index) = j.position("parts", &p.id) else {
                continue;
            };
            out.extend(part_outside_in(&l.setup, index, p, &stock, self.units()));
        }
        let machine = j.machine_id().unwrap_or_default().to_owned();
        let inline = &j.job["machine"]["inline"];
        let m = if inline.is_object() {
            Some(inline)
        } else {
            self.ws
                .machines
                .iter()
                .find(|m| m["id"] == machine.as_str())
        };
        if let Some(axes) = m.and_then(travels) {
            let u = self.units();
            // A setup that turns the part: the room its stock sweeps, about the machine's axis.
            let turning = setup["workholding"]["rotary"]["joint"].as_str();
            let turn = turning.and_then(|j| m.and_then(|m| rotary_dir(m, j)).map(|d| (j, d)));
            // A rotary joint the machine lacks is the validator's error, not a notice.
            if turning.is_none() || turn.is_some() {
                out.extend(stock_over_travel_turning_in(
                    (&l.setup, si),
                    &stock,
                    &machine,
                    &axes,
                    turn,
                    u,
                ));
            }
        }
        // The setup is named once there are two (M2c.10): "the stock of setup top", or "the
        // stock" of the job's one.
        if self.quiet_setup() {
            let of = format!(" of setup {}", l.setup);
            for n in &mut out {
                n.text = n.text.replace(&of, "");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
