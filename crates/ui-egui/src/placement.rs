//! Placement (M2b.16, UX-9 of the UI review, D59): the presets of the Geometry tab's *Place*
//! group (M2g.14) that place the selected part on the selected setup's stock, drawn as a picker
//! (M2c.8, `placement/picker.rs`) with *Centre on the stock top* and *Part zero on the origin*
//! beside it, and
//! the notices for a part outside its setup's stock and a stock larger than the machine's
//! travel.
//!
//! Everything here is worked out from what the shell already has: the 3D view's scene of the
//! selected setup (`view.scene`: each part's box and the stock box in the setup's workpiece
//! frame, and where that frame's zero lies in the job frame), the open job (`job.get`) and the
//! machine library (`machine.list`, each linear axis with its travel). No command runs for a
//! notice. A preset is one `job.edit` of the part's transform: one undo step.
//!
//! **Frames (rule 7).** The boxes are in the workpiece frame, whose axes are the setup's own:
//! "top" is the frame's +Z side of the stock, whatever the job frame calls up. A move worked
//! out there goes back to the job frame through the setup's orientation (`wcs.orientation`,
//! row-major from the job frame to the workpiece frame: a move `d` there is `Rᵀ d` in the job
//! frame), never assuming the two frames' axes agree. A drawing is flat: its top and bottom
//! are its plane; its depth comes from its operations.
//!
//! **Precision.** The scene's points are `f32`, so a box is good to about 1e-7 of its size,
//! and a drawing's arcs come as chords within the scene's tolerance (0.01 mm). A moved
//! coordinate of the transform is rounded to 0.0001 mm, so the job file reads as typed.

use crate::Shell;
use crate::messages::code;
use crate::theme;
use crate::units::Units;
use crate::view3d::ViewState;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use crate::view3d::scene::PartBox;
use egui::Ui;
use pathcraft_engine::Location;
use serde_json::Value;
use serde_json::json;

/// How far a part may lie past its stock, or a stock past the machine's travel, before a
/// notice says so, mm: room for the scene's `f32` points, not a machining tolerance.
pub const SLACK: f64 = 0.001;

/// The grid a moved coordinate is rounded to, mm.
pub const ROUND: f64 = 1e-4;

/// A part's transform when the job gives none (the job format's identity; `pathcraft-job` is
/// only a dependency of the test harness, so its constant is not used here).
const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A setup's orientation when the job gives none (the identity rotation).
const ROT_IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Where along one of the stock's axes a part goes: its low side on the stock's, its middle
/// over the stock's middle, or its high side on the stock's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pos {
    Min,
    Mid,
    Max,
}

impl Pos {
    /// Low to high.
    pub const ALL: [Pos; 3] = [Pos::Min, Pos::Mid, Pos::Max];

    fn index(self) -> usize {
        match self {
            Pos::Min => 0,
            Pos::Mid => 1,
            Pos::Max => 2,
        }
    }
}

/// One way to place a part on the stock. The picker (`placement/picker.rs`) offers [`Preset::Xy`] as a
/// 3 × 3 grid (the stock seen from above) and [`Preset::Z`] as three levels (the stock seen
/// from the front); [`Preset::CentreOnTop`] (both at once, the usual place of a drawing) and
/// [`Preset::Origin`] (no place on the stock) are buttons beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// In X and Y only: a corner, the middle of an edge or the centre (min X is the left, min
    /// Y the front, as the origin corner picker says); its height stays.
    Xy { x: Pos, y: Pos },
    /// In Z only: its top on the stock's top, its middle at the stock's half height, or its
    /// bottom on the stock's bottom (in the setup's frame); X and Y stay.
    Z(Pos),
    /// Centred in X and Y, its top on the stock's top.
    CentreOnTop,
    /// Its own zero (the file's 0, 0, 0) on the setup's coordinate origin.
    Origin,
}

/// The Geometry tab's group of the presets (M2g.14).
pub const PLACE_GROUP: &str = "Place";

/// How the placement picker is used, in each cell's tooltip.
pub const PICKER_ABOUT: &str = "Seen from above on the left (the back at the top) for X and Y, \
     from the front on the right for Z: each spot moves the selected part along those axes only. \
     A filled one is where the part sits now.";

pub const BACK_LEFT: &str = "Place: back left corner";
pub const BACK: &str = "Place: middle of the back";
pub const BACK_RIGHT: &str = "Place: back right corner";
pub const LEFT: &str = "Place: middle of the left side";
pub const CENTRE: &str = "Place: centre";
pub const RIGHT: &str = "Place: middle of the right side";
pub const FRONT_LEFT: &str = "Place: front left corner";
pub const FRONT: &str = "Place: middle of the front";
pub const FRONT_RIGHT: &str = "Place: front right corner";
pub const TOP: &str = "Place: top on the stock's top";
pub const MIDDLE: &str = "Place: middle at the stock's half height";
pub const BOTTOM: &str = "Place: bottom on the stock's bottom";
pub const CENTRE_ON_TOP: &str = "Centre on the stock top";
pub const ORIGIN: &str = "Part zero on the origin";

/// The grid's labels, `[y][x]`, low to high.
const GRID_LABELS: [[&str; 3]; 3] = [
    [FRONT_LEFT, FRONT, FRONT_RIGHT],
    [LEFT, CENTRE, RIGHT],
    [BACK_LEFT, BACK, BACK_RIGHT],
];

/// What a preset of the *Place* group does, in a sentence that holds for any part: the start
/// of its tooltip on the ribbon (`crate::ribbon::what`); [`Preset::what`] says it for the
/// selected part.
pub fn what(label: &str) -> Option<&'static str> {
    let p = Preset::all().find(|p| p.label() == label)?;
    Some(match p {
        Preset::Xy { .. } => {
            "Moves the selected part in X and Y to this place on the selected setup's stock, \
             seen from above; its height stays"
        }
        Preset::Z(_) => {
            "Moves the selected part in Z to this level of the selected setup's stock, seen \
             from the front; X and Y stay"
        }
        Preset::CentreOnTop => {
            "Centres the selected part on the selected setup's stock in X and Y, its top on \
             the stock's top"
        }
        Preset::Origin => {
            "Puts the selected part's own zero (0, 0, 0 in its file) on the selected setup's \
             coordinate origin"
        }
    })
}

/// The prefix of the picker's labels, which the words of a summary leave out.
const PLACE: &str = "Place: ";

impl Preset {
    /// The picker's grid as it is drawn, seen from above: the back row first, left to right.
    pub const GRID: [Preset; 9] = {
        let mut out = [Preset::CentreOnTop; 9];
        let mut i = 0;
        while i < 9 {
            let y = [Pos::Max, Pos::Mid, Pos::Min][i / 3];
            let x = Pos::ALL[i % 3];
            out[i] = Preset::Xy { x, y };
            i += 1;
        }
        out
    };

    /// The picker's Z levels as they are drawn, top first.
    pub const LEVELS: [Preset; 3] = [
        Preset::Z(Pos::Max),
        Preset::Z(Pos::Mid),
        Preset::Z(Pos::Min),
    ];

    /// The buttons beside the picker.
    pub const BUTTONS: [Preset; 2] = [Preset::CentreOnTop, Preset::Origin];

    /// Every preset: the grid, the levels and the buttons.
    pub fn all() -> impl Iterator<Item = Preset> {
        Preset::GRID
            .into_iter()
            .chain(Preset::LEVELS)
            .chain(Preset::BUTTONS)
    }

    /// The accessibility label of its cell or button, which tests and agents click it by.
    pub fn label(self) -> &'static str {
        match self {
            Preset::Xy { x, y } => GRID_LABELS[y.index()][x.index()],
            Preset::Z(Pos::Max) => TOP,
            Preset::Z(Pos::Mid) => MIDDLE,
            Preset::Z(Pos::Min) => BOTTOM,
            Preset::CentreOnTop => CENTRE_ON_TOP,
            Preset::Origin => ORIGIN,
        }
    }

    /// Its name in words, for a summary or a note: the label without "Place: ", lower case.
    pub fn name(self) -> String {
        let l = self.label();
        l.strip_prefix(PLACE).unwrap_or(l).to_lowercase()
    }

    /// What it does, in a sentence (its tooltip); `drawing` for a flat part.
    pub fn what(self, drawing: bool, register: &str) -> String {
        let top = if drawing { "its plane" } else { "its top" };
        let bottom = if drawing { "its plane" } else { "its bottom" };
        let middle = if drawing { "its plane" } else { "its middle" };
        match self {
            Preset::Xy {
                x: Pos::Mid,
                y: Pos::Mid,
            } => "Its middle over the stock's middle in X and Y; its height stays.".to_owned(),
            Preset::Xy { x: Pos::Mid, y } => format!(
                "Against the stock's {}, its middle over the stock's middle in X; its height \
                 stays.",
                if y == Pos::Max {
                    "back (Y max)"
                } else {
                    "front (Y min)"
                }
            ),
            Preset::Xy { x, y: Pos::Mid } => format!(
                "Against the stock's {}, its middle over the stock's middle in Y; its height \
                 stays.",
                if x == Pos::Max {
                    "right side (X max)"
                } else {
                    "left side (X min)"
                }
            ),
            Preset::Xy { .. } => format!(
                "Its {} on the stock's (left is X min, front Y min); its height stays.",
                self.name()
            ),
            Preset::Z(Pos::Max) => format!(
                "{} on the stock's top (+Z of the workpiece frame); X and Y stay.",
                capital(top)
            ),
            Preset::Z(Pos::Mid) => format!(
                "{} halfway up the stock (along Z of the workpiece frame); X and Y stay.",
                capital(middle)
            ),
            Preset::Z(Pos::Min) => format!(
                "{} on the stock's bottom (−Z of the workpiece frame); X and Y stay.",
                capital(bottom)
            ),
            Preset::CentreOnTop => format!(
                "Centred on the stock in X and Y, {top} on the stock's top (+Z of the workpiece \
                 frame): the centre and the top of the picker in one step."
            ),
            Preset::Origin => format!(
                "Its own zero (0, 0, 0 in the file) on the coordinate origin \
                 ({register}); it has no place on the picker's stock."
            ),
        }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The move in the workpiece frame that puts `part` where `preset` says on `stock`; `None`
/// for [`Preset::Origin`], which is a place of its own ([`placed`]).
pub fn shift(preset: Preset, part: &Bounds, stock: &Bounds) -> Option<[f64; 3]> {
    let to = |i: usize, pos: Pos| match pos {
        Pos::Min => stock.min[i] - part.min[i],
        Pos::Mid => (stock.min[i] + stock.max[i] - part.min[i] - part.max[i]) / 2.0,
        Pos::Max => stock.max[i] - part.max[i],
    };
    Some(match preset {
        Preset::Xy { x, y } => [to(0, x), to(1, y), 0.0],
        Preset::Z(z) => [0.0, 0.0, to(2, z)],
        Preset::CentreOnTop => [to(0, Pos::Mid), to(1, Pos::Mid), to(2, Pos::Max)],
        Preset::Origin => return None,
    })
}

/// Does `part` sit where `preset` puts it (within [`SLACK`])? The picker shows such a cell
/// selected; never for [`Preset::Origin`].
pub fn sits(preset: Preset, part: &Bounds, stock: &Bounds) -> bool {
    shift(preset, part, stock).is_some_and(|d| d.iter().all(|v| v.abs() <= SLACK))
}

/// `x` on the [`ROUND`] grid, never `-0`.
fn round(x: f64) -> f64 {
    let r = (x / ROUND).round() * ROUND;
    if r == 0.0 { 0.0 } else { r }
}

/// What the presets need, from the scene of the selected setup.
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

/// The part's transform after `preset`: its 3 × 3 part unchanged, its move shifted (rounded to
/// [`ROUND`] where it changes). An error says why it cannot be worked out.
pub fn placed(
    transform: [[f64; 4]; 3],
    preset: Preset,
    p: &Placing,
) -> Result<[[f64; 4]; 3], String> {
    let mut t = transform;
    let target: [Option<f64>; 3] = match shift(preset, &p.part.bounds, &p.stock) {
        Some(d) => {
            // A move d in the workpiece frame is Rᵀ d in the job frame.
            let r = &p.orientation;
            let job = [0, 1, 2].map(|k| (0..3).map(|i| r[i][k] * d[i]).sum::<f64>());
            [0, 1, 2].map(|k| (job[k] != 0.0).then(|| t[k][3] + job[k]))
        }
        None => {
            let o = p.origin.ok_or_else(|| {
                "the 3D view's scene does not say where the coordinate origin is".to_owned()
            })?;
            o.map(Some)
        }
    };
    for (row, v) in t.iter_mut().zip(target) {
        if let Some(v) = v {
            if !v.is_finite() {
                return Err("the new position is not a finite number".to_owned());
            }
            row[3] = round(v);
        }
    }
    Ok(t)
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

/// The linear axes of a machine as `machine.list` or an inline machine gives them; `None` when
/// the machine has a rotary axis (its stock turns, so its extent along the linear axes depends
/// on the joints: no notice yet, M6) or an axis without its travel.
pub fn travels(machine: &Value) -> Option<Vec<Travel>> {
    let axes = machine["axes"].as_array()?;
    let mut out = Vec::new();
    for a in axes {
        if a["kind"].as_str()? != "linear" {
            return None;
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
    let size = [0, 1, 2].map(|i| stock.max[i] - stock.min[i]);
    let n = |x: f64| match u {
        Units::Mm => mm(x),
        Units::Inch => u.num(x),
    };
    let over: Vec<String> = axes
        .iter()
        .filter_map(|a| {
            let extent: f64 = (0..3).map(|i| a.dir[i].abs() * size[i]).sum();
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
    Some(Notice {
        code: code::STOCK_OVER_TRAVEL,
        text: format!(
            "The stock of setup {} ({} × {} × {}) is larger than machine {machine} can \
             travel: {}",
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

/// The parts setup `s` uses: its operations' parts, the part its stock is made from and the
/// one it is verified against; every part when it names none yet.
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
    }
    add(&setup["stock"]["shape"]["from_part"]["part"]);
    add(&setup["verify_part"]);
    (!ids.is_empty()).then_some(ids)
}

impl Shell {
    /// What the presets need for part `id`, or why they cannot run.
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

    /// What the Geometry tab's *Place* group acts on (M2g.14): the selected part (its index
    /// in the job and its value) and what its presets need, or why they cannot run. The
    /// reasons are the Arrange group's (`Shell::arrange_target`: no job, no part selected,
    /// its fields changed and not applied), then *Move / turn* on, then [`Shell::placing`]'s.
    pub(crate) fn place_target(&self) -> Result<(usize, Value, Placing), String> {
        let t = self.arrange_target()?;
        if self.move_turn_mode().is_some() {
            return Err(
                "Moving now: Done or Cancel in the 3D view first (the move was worked out from \
                 where the part is)"
                    .to_owned(),
            );
        }
        let j = self.ws.job.as_ref().ok_or("Open a job first")?;
        let i = j
            .position("parts", &t.part)
            .ok_or("Select a part first, in the job tree or the 3D view")?;
        let part = j.job["parts"][i].clone();
        Ok((i, part, self.placing(&t.part)?))
    }

    /// The Geometry tab's *Place* group (M2g.14): the picker and its two buttons, acting on
    /// the selected part, each one `job.edit` of its transform. Without a part they can place,
    /// they are disabled with the reason in their tooltips (D62).
    pub(crate) fn place_group(&mut self, ui: &mut Ui) {
        let target = self.place_target();
        let part = target.as_ref().ok().map(|(_, p, _)| p);
        let drawing = part.is_some_and(|p| {
            p["source"]["format"]
                .as_str()
                .is_some_and(|f| matches!(f, "dxf" | "svg"))
        });
        let register = self
            .ws
            .job
            .as_ref()
            .zip(self.setup_index())
            .and_then(|(j, i)| j.setups().get(i)?["wcs"]["register"].as_str())
            .unwrap_or("the work offset")
            .to_owned();
        // Which stock, once there are two setups; a drawing's flatness.
        let mut about = String::new();
        if let Ok((_, _, p)) = &target
            && self.setups.len() > 1
        {
            about.push_str(&format!(
                "\nOn the stock of setup {}, the selected one; the part moves for every setup.",
                p.setup
            ));
        }
        if drawing {
            about.push_str(
                "\nA drawing is flat: its top and bottom are its plane; its depth comes from its \
                 operations.",
            );
        }
        let why = target.as_ref().err().map(String::as_str);
        let mut clicked = None;
        theme::ribbon_group(ui, PLACE_GROUP, |ui| {
            let tip = |preset: Preset| {
                format!(
                    "{}\n{PICKER_ABOUT}{about}\n{}",
                    preset.what(drawing, &register),
                    crate::actions::tooltip(preset.label()).unwrap_or_default()
                )
            };
            let at = |preset: Preset| {
                target
                    .as_ref()
                    .is_ok_and(|(_, _, p)| sits(preset, &p.part.bounds, &p.stock))
            };
            let look = picker::Look {
                enabled: target.is_ok(),
                drawing,
                why,
            };
            let id = egui::Id::unique("pathcraft_place_picker");
            clicked = picker::picker(ui, id, &look, &at, &tip);
            theme::ribbon_stack(ui, |ui| {
                for preset in Preset::BUTTONS {
                    // After what it does ([`what`]): the work offset the origin is, which
                    // stock, a drawing's flatness.
                    let mut note = match preset {
                        Preset::Origin => format!("The coordinate origin is {register}."),
                        _ => String::new(),
                    };
                    note.push_str(&about);
                    let note = note.trim_start().to_owned();
                    if crate::ribbon::ribbon_button_note(
                        ui,
                        preset.label(),
                        crate::ribbon::Size::Small,
                        theme::Tone::Normal,
                        why.map_or(Ok(()), Err),
                        (!note.is_empty()).then_some(note.as_str()),
                    ) {
                        clicked = Some(preset);
                    }
                }
            });
        });
        if let (Some(preset), Ok((i, part, p))) = (clicked, &target) {
            self.place(*i, part, preset, p);
        }
    }

    /// Applies `preset` to part `index`: one `job.edit` (one undo step), or a note that nothing
    /// changed.
    fn place(&mut self, index: usize, part: &Value, preset: Preset, p: &Placing) {
        let id = part["id"].as_str().unwrap_or_default();
        self.begin(crate::messages::Scope::Edit(format!("part:{id}")));
        let new = transform_of(part).and_then(|t| Ok((t, placed(t, preset, p)?)));
        let (old, new) = match new {
            Ok(x) => x,
            Err(e) => {
                self.msgs.push(
                    pathcraft_engine::Severity::Error,
                    code::CANNOT_PLACE,
                    format!("Place part {id} ({}): {e}", preset.name()),
                    Some(Location::Job {
                        pointer: format!("/parts/{index}/transform"),
                    }),
                    None,
                );
                return;
            }
        };
        if new == old {
            self.msgs.push(
                pathcraft_engine::Severity::Info,
                code::NOTHING_CHANGED,
                format!(
                    "Part {id} is already there ({}); no command was sent",
                    preset.name()
                ),
                None,
                None,
            );
            return;
        }
        self.edit(
            "job.edit",
            json!({
                "patch": [{
                    "op": "add",
                    "path": format!("/parts/{index}/transform"),
                    "value": new,
                }],
                "summary": format!(
                    "place part {id} on the stock{}: {}",
                    self.of_setup(&p.setup),
                    preset.name()
                ),
            }),
        );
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
                .map(|n| (n.code, n.text, Location::Job { pointer: n.pointer }))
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
            out.extend(stock_over_travel_in(
                (&l.setup, si),
                &stock,
                &machine,
                &axes,
                u,
            ));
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

mod picker;

#[cfg(test)]
mod tests;
