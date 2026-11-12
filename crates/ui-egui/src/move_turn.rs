//! *Move / turn* (M2e.7): the mode the Arrange group's button starts (`crate::arrange`), in
//! which the selected part is moved along and turned about the axes of the frame the 3D view
//! shows by dragging handles there (`crate::view3d::handles`): three arrows and three rings at
//! the part's centre. While a handle is dragged a translucent ghost shows where the part would
//! go; the part itself stays put. Several drags add up; *Done* sends them as one
//! `part.transform`, one undo step, and ends the mode. *Cancel* and Escape (while no text field
//! has the focus, before any shortcut) end it and send nothing, as does leaving the part:
//! another node selected, the job closed, the part removed or its transform changed by another
//! edit (an undo), or the part no longer movable (`Shell::arrange_target`). The mode and *Lay
//! flat* (`crate::lay_flat`) are never on together: each one's button is disabled while the
//! other is on.
//!
//! Source: a linear map about a fixed point, and its conjugation by a translation (a turn
//! about `p + d` after a move by `d` is the move after the turn about `p`): Shirley and
//! Marschner, *Fundamentals of Computer Graphics*, 3rd ed., §6.1–6.3; snapping to a 1–2–5 grid
//! of steps as the scale bars of plots do.
//!
//! **Steps, not a matrix.** The shell keeps what was dragged as the turns in order, each about
//! one axis by a number of degrees, and the move so far. Every turn keeps the same point, the
//! pivot: the part's centre (its box's, in the frame the view shows, on the engine's 0.0001 mm
//! grid) when the mode started. A turn about the pivot moved by `d` after a move by `d` is the
//! same map as the turn about the pivot before that move, so any order of drags is the turns
//! about the pivot, then one move: what *Done* sends ([`MoveTurnMode::steps`]), each turn a
//! step of its own (`about` the pivot), the move last. The engine works the transform out from
//! them; a turn by a multiple of 90° stays exact. Turns after one another about the same axis
//! add up into one step; a sum of a whole turn drops it. The ghost is drawn with a map the shell
//! composes from the same steps ([`MoveTurnMode::ghost`]), for display only.
//!
//! **Snapping.** A move snaps the part's total move along the axis to a grid of 1, 2 or 5 times
//! a power of ten (in mm, or in inches when lengths are shown in inches), the finest whose step
//! is at least [`GRID_PX`] points on screen ([`grid_step`]); each step is a whole number of the
//! engine's 0.0001 mm grid, so the command keeps the value as sent. Nearer than [`SNAP_PX`]
//! points to where a side or the centre of the part's box (after the turns) lies on a side or
//! the centre of the stock's box along that axis, the move snaps there instead
//! ([`MoveTurnMode::snap_move`]); the banner names it and the view outlines that plane of the
//! stock. A turn snaps to [`TURN_SNAP`] degrees. Holding Ctrl (⌘ on a Mac) while dragging
//! turns snapping off: a move is then rounded to the engine's grid, a turn to 0.01°.
//!
//! **A drawing** keeps to what it can take (architecture §3): the engine's rule
//! (`pathcraft_engine::commands::part::drawing_refusal`) is asked for a turn about each axis,
//! and only the handles it allows are drawn: the three arrows and the ring about Z where the
//! frame's Z is the drawing's normal. *Done* asks it again for every step and sends nothing it
//! refuses.
//!
//! Rule 7: the axes and points are the frame the view shows, the selected setup's workpiece
//! frame (the job frame for a job without a setup), and the steps name that frame; *Done* sends
//! nothing while the view shows another.

use crate::Shell;
use crate::arrange::Target;
use crate::theme;
use crate::theme::ActionButton;
use crate::units::Units;
use crate::view3d::ViewState;
use crate::view3d::handles::Handle;
use crate::view3d::handles::MoveSpec;
use crate::view3d::handles::SnapMark;
use crate::view3d::scene::Bounds;
use crate::view3d::scene::Frame;
use crate::workspace::Selection;
use pathcraft_engine::transform as tf;
use serde_json::Value;
use serde_json::json;

/// The Arrange group's button, as the ribbon and the accessibility tree name it.
pub const MOVE_TURN: &str = "Move / turn";
/// The banner's buttons, as the accessibility tree names them; they show "Done" and "Cancel".
pub const DONE: &str = "Done moving";
pub const CANCEL: &str = "Cancel moving";
/// The gestures: a drag of an arrow or a ring while the mode is on. They run nothing; the UI
/// tests drag by these names.
pub const DRAG_MOVE: &str = "Drag an arrow to move the part";
pub const DRAG_TURN: &str = "Drag a ring to turn the part";

/// The banner's tooltip: what the pointer and the keys do.
pub const KEYS: &str = "Drag an arrow to move the part along that axis, a ring to turn it about \
                        that axis through its centre; the ghost shows where it goes. Moves snap \
                        to the grid and to the stock's sides and centre, turns to 15°; hold Ctrl \
                        (⌘ on a Mac) while dragging to turn snapping off. Drag elsewhere to \
                        orbit, as always. Done applies it all as one change; Escape or Cancel \
                        changes nothing.";

/// How near on screen, points, a side or the centre of the part comes to one of the stock's
/// before a move snaps to it.
pub const SNAP_PX: f64 = 10.0;
/// The least size of a step of the move grid on screen, points.
pub const GRID_PX: f64 = 12.0;
/// What a turn snaps to, degrees.
pub const TURN_SNAP: f64 = 15.0;
/// Most turns kept (with the move, `part.transform`'s most steps).
pub const MAX_TURNS: usize = pathcraft_engine::commands::part::MAX_STEPS - 1;

/// The grid step of a move, mm: the finest of 1, 2 and 5 times a power of ten (of mm, or of
/// inches in inch units) at least [`GRID_PX`] points long at `mm_per_point`; from 0.001 of the
/// unit up. Each is a whole number of the engine's 0.0001 mm grid.
pub fn grid_step(mm_per_point: f64, units: Units) -> f64 {
    // The least step in grid ticks (0.0001 mm): 0.001 mm or 0.001 in.
    let base: u64 = match units {
        Units::Mm => 10,
        Units::Inch => 254,
    };
    let least = GRID_PX * mm_per_point;
    let mut ticks = base;
    let mut decade = base;
    for _ in 0..12 {
        for k in [1u64, 2, 5] {
            ticks = decade.saturating_mul(k);
            let mm = ticks as f64 / 1e4;
            if mm >= least || !least.is_finite() {
                return mm;
            }
        }
        decade = decade.saturating_mul(10);
    }
    ticks as f64 / 1e4
}

/// `x` to the nearest multiple of `step` (mm, a whole number of grid ticks), on the engine's
/// grid.
fn to_step(x: f64, step: f64) -> f64 {
    let ticks = (step * 1e4).round();
    if !(ticks >= 1.0 && x.is_finite()) {
        return tf::on_grid(x);
    }
    let k = (x * 1e4 / ticks).round();
    tf::on_grid(k * ticks / 1e4)
}

/// Degrees to 0.01°, in (−180, 180].
fn normal_degrees(d: f64) -> f64 {
    let d = ((d * 100.0).round() / 100.0).rem_euclid(360.0);
    let d = if d > 180.0 { d - 360.0 } else { d };
    if d == 0.0 { 0.0 } else { d }
}

/// Where along an axis: the box's low side, its middle, its high side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Low,
    Middle,
    High,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Low, Side::Middle, Side::High];

    fn of(self, lo: f64, hi: f64) -> f64 {
        match self {
            Side::Low => lo,
            Side::Middle => (lo + hi) / 2.0,
            Side::High => hi,
        }
    }

    /// In words along axis `k`: the left and right side in X, the front and back in Y, the
    /// bottom and top in Z, the middle in each.
    pub fn words(self, k: usize) -> String {
        match (self, k) {
            (Side::Middle, k) => {
                format!("middle in {}", crate::view3d::handles::axis_name(k))
            }
            (Side::Low, 0) => "left side".into(),
            (Side::High, 0) => "right side".into(),
            (Side::Low, 1) => "front".into(),
            (Side::High, 1) => "back".into(),
            (Side::Low, _) => "bottom".into(),
            (Side::High, _) => "top".into(),
        }
    }
}

/// How a drag's value was found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Snap {
    /// The move's total along the axis is a multiple of `step` mm.
    Grid { step: f64 },
    /// The part's `part` side lies on the stock's `stock` side along `axis`, at `at`.
    Stock {
        axis: usize,
        part: Side,
        stock: Side,
        at: f64,
    },
    /// A multiple of [`TURN_SNAP`].
    Angle,
    /// Ctrl held: no snapping.
    Free,
}

impl Snap {
    /// For the banner.
    pub fn words(&self, units: Units) -> String {
        match self {
            Snap::Grid { step } => format!("Snaps to a grid of {}", units.len(*step)),
            Snap::Stock {
                axis, part, stock, ..
            } => format!(
                "Snapped: the part's {} on the stock's {}",
                part.words(*axis),
                stock.words(*axis)
            ),
            Snap::Angle => format!("Snaps to {TURN_SNAP}°"),
            Snap::Free => "Snapping off (Ctrl held)".to_owned(),
        }
    }
}

/// The drag under way, snapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Active {
    pub handle: Handle,
    /// A move: the total move along the axis with this drag (mm); a turn: this drag's degrees.
    pub value: f64,
    pub snap: Snap,
}

/// A part being moved and turned.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveTurnMode {
    pub part: String,
    /// The setup whose workpiece frame the steps are in; `None`: the job frame.
    pub setup: Option<String>,
    pub drawing: bool,
    /// The part's transform in the job when the mode started: another edit of it ends the mode.
    start: Value,
    /// The point every turn keeps (the view's frame, mm, on the engine's grid).
    pub pivot: [f64; 3],
    /// The turns so far, in order: (axis, degrees).
    pub turns: Vec<(usize, f64)>,
    /// The move so far (the view's frame, mm, on the engine's grid).
    pub offset: [f64; 3],
    pub active: Option<Active>,
    /// The handles the part can take ([`Handle::ALL`]'s order).
    pub allowed: [bool; 6],
    /// The part's box after the turns, before the move (the view's frame).
    turned: Option<Bounds>,
    /// Why the last drag or *Done* did nothing, for the banner.
    pub note: Option<String>,
}

impl MoveTurnMode {
    /// Something to apply.
    pub fn pending(&self) -> bool {
        !self.turns.is_empty() || self.offset != [0.0; 3]
    }

    /// The steps *Done* sends: each turn about the pivot, then the move.
    pub fn steps(&self) -> Vec<Value> {
        let mut out: Vec<Value> = self
            .turns
            .iter()
            .map(|&(k, d)| turn_step(k, d, self.pivot))
            .collect();
        if self.offset != [0.0; 3] {
            out.push(json!({ "move": { "by": self.offset } }));
        }
        out
    }

    /// The turns and the drag under way, if it turns.
    fn turns_with_active(&self) -> Vec<(usize, f64)> {
        let mut turns = self.turns.clone();
        if let Some(Active {
            handle: Handle::Turn(k),
            value,
            ..
        }) = self.active
        {
            turns.push((k, value));
        }
        turns
    }

    /// The move with the drag under way, if it moves.
    fn offset_with_active(&self) -> [f64; 3] {
        let mut o = self.offset;
        if let Some(Active {
            handle: Handle::Move(k),
            value,
            ..
        }) = self.active
            && let Some(v) = o.get_mut(k)
        {
            *v = value;
        }
        o
    }

    /// Where the handles are: the pivot moved as far as the part.
    pub fn centre(&self) -> [f64; 3] {
        let o = self.offset_with_active();
        [0, 1, 2].map(|i| self.pivot[i] + o[i])
    }

    /// The map of the view's frame that takes the part where the steps and the drag under way
    /// would put it, for drawing the ghost (display only; the engine works out the transform).
    pub fn ghost(&self) -> tf::Affine {
        let mut a = turns_map(&self.turns_with_active(), self.pivot);
        let o = self.offset_with_active();
        for (row, d) in a.iter_mut().zip(o) {
            row[3] += d;
        }
        a
    }

    /// A move of `raw` mm along axis `k` (from the drag's start) snapped: the new total move
    /// along it and how it was found. `mm_per_point` sets the grid and how near a snap to the
    /// stock (`stock`, the view's frame) must come.
    pub fn snap_move(
        &self,
        k: usize,
        raw: f64,
        free: bool,
        mm_per_point: f64,
        units: Units,
        stock: Option<Bounds>,
    ) -> (f64, Snap) {
        let before = self.offset.get(k).copied().unwrap_or_default();
        let total = before + raw;
        if free {
            return (tf::on_grid(total), Snap::Free);
        }
        let reach = SNAP_PX * mm_per_point;
        if let (Some(s), Some(b)) = (stock, self.turned) {
            let (slo, shi) = (s.min.get(k).copied(), s.max.get(k).copied());
            let (plo, phi) = (b.min.get(k).copied(), b.max.get(k).copied());
            if let (Some(slo), Some(shi), Some(plo), Some(phi)) = (slo, shi, plo, phi) {
                let mut best: Option<(f64, f64, Side, Side)> = None;
                for ps in Side::ALL {
                    for ss in Side::ALL {
                        let want = ss.of(slo, shi) - ps.of(plo, phi);
                        let off = (want - total).abs();
                        if off <= reach && best.is_none_or(|(o, ..)| off < o) {
                            best = Some((off, want, ps, ss));
                        }
                    }
                }
                if let Some((_, want, part, stock)) = best {
                    return (
                        tf::on_grid(want),
                        Snap::Stock {
                            axis: k,
                            part,
                            stock,
                            at: stock.of(slo, shi),
                        },
                    );
                }
            }
        }
        let step = grid_step(mm_per_point, units);
        (to_step(total, step), Snap::Grid { step })
    }

    /// A turn of `raw` degrees snapped: to [`TURN_SNAP`], or to 0.01° when `free`.
    pub fn snap_turn(raw: f64, free: bool) -> (f64, Snap) {
        if free {
            ((raw * 100.0).round() / 100.0, Snap::Free)
        } else {
            ((raw / TURN_SNAP).round() * TURN_SNAP, Snap::Angle)
        }
    }

    /// The drag under way let go: it joins the steps. `Err` says why it did not.
    fn commit(&mut self) -> Result<(), String> {
        let Some(a) = self.active.take() else {
            return Ok(());
        };
        match a.handle {
            Handle::Move(k) => {
                if let Some(v) = self.offset.get_mut(k) {
                    *v = tf::on_grid(a.value);
                }
            }
            Handle::Turn(k) => {
                let d = normal_degrees(a.value);
                if d == 0.0 {
                    return Ok(());
                }
                let full = self.turns.len() >= MAX_TURNS;
                match self.turns.last_mut() {
                    Some((last, sum)) if *last == k => {
                        *sum = normal_degrees(*sum + d);
                        if *sum == 0.0 {
                            self.turns.pop();
                        }
                    }
                    _ if full => {
                        return Err(format!(
                            "{MAX_TURNS} turns are the most one change takes: press Done, then \
                             go on"
                        ));
                    }
                    _ => self.turns.push((k, d)),
                }
            }
        }
        Ok(())
    }

    /// What is pending, in words: the move along each axis and the turns.
    pub fn summary(&self, units: Units) -> String {
        let o = self.offset_with_active();
        let turns = self.turns_with_active();
        let mut parts = Vec::new();
        if o != [0.0; 3] {
            parts.push(format!(
                "Move X {}, Y {}, Z {}",
                signed(units, o[0]),
                signed(units, o[1]),
                signed(units, o[2])
            ));
        }
        let turned: Vec<String> = turns
            .iter()
            .filter(|(_, d)| *d != 0.0)
            .map(|&(k, d)| {
                format!(
                    "{}° about {}",
                    crate::units::trimmed(d, 2),
                    crate::view3d::handles::axis_name(k)
                )
            })
            .collect();
        if !turned.is_empty() {
            parts.push(format!("turn {}", turned.join(", then ")));
        }
        if parts.is_empty() {
            "No change yet".to_owned()
        } else {
            parts.join("; ")
        }
    }
}

/// A length with its sign and unit (`+10 mm`, `0 mm`).
fn signed(units: Units, mm: f64) -> String {
    let s = units.len(mm);
    if mm > 0.0 { format!("+{s}") } else { s }
}

/// The `part.transform` step that turns by `degrees` about axis `k` through `pivot`; a whole
/// number of degrees is sent as one.
fn turn_step(k: usize, degrees: f64, pivot: [f64; 3]) -> Value {
    let axis = ["x", "y", "z"].get(k).copied().unwrap_or("z");
    let d = if degrees.fract() == 0.0 && degrees.abs() < 1e9 {
        json!(degrees as i64)
    } else {
        json!(degrees)
    };
    json!({ "turn": { "axis": axis, "degrees": d, "about": pivot } })
}

/// The turns `turns`, in order, each about `pivot`, as one map.
fn turns_map(turns: &[(usize, f64)], pivot: [f64; 3]) -> tf::Affine {
    let mut a = tf::about(&tf::MAT_IDENTITY, [0.0; 3]);
    for &(k, d) in turns {
        let mut axis = [0.0; 3];
        if let Some(v) = axis.get_mut(k) {
            *v = 1.0;
        }
        a = tf::compose(&tf::about(&tf::turn(axis, d), pivot), &a);
    }
    a
}

fn apply(t: &tf::Affine, p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| (0..3).map(|k| t[i][k] * p[k]).sum::<f64>() + t[i][3])
}

impl Shell {
    /// The mode, while a part is moved and turned.
    pub fn move_turn_mode(&self) -> Option<&MoveTurnMode> {
        self.move_turn.as_ref()
    }

    /// The frame the 3D view shows as a setup (`None`: the job frame), when it shows the
    /// selected setup's part `part`, up to date; otherwise why not.
    fn shown_frame(&self, part: &str) -> Result<Option<String>, String> {
        let ViewState::Ready(l) = self.view.state() else {
            return Err(format!("The 3D view does not show part {part} yet"));
        };
        let shown = match l.frame {
            Frame::Workpiece => Some(l.setup.clone()),
            Frame::Job => None,
        };
        let has = self.view.pick_scene().is_some_and(|s| s.has_part(part));
        if !has || shown != self.setup || self.view_setup != self.setup {
            return Err(format!("The 3D view does not show part {part} yet"));
        }
        Ok(shown)
    }

    /// Why *Move / turn* cannot start now; `Ok` with the part when it can.
    pub(crate) fn move_turn_why_not(&self) -> Result<Target, String> {
        let t = self.arrange_target()?;
        if self.lay_flat_mode().is_some() {
            return Err(
                "Laying flat now: click a face of the part in the 3D view, or Escape".to_owned(),
            );
        }
        if self.move_turn.is_some() {
            return Err(
                "Moving now: drag the handles in the 3D view, then Done or Cancel".to_owned(),
            );
        }
        let shown = self.shown_frame(&t.part)?;
        if shown != t.setup {
            return Err(format!("The 3D view does not show part {} yet", t.part));
        }
        Ok(t)
    }

    /// The part's box in the view's frame after `turns` about `pivot`.
    fn turned_box(&self, part: &str, turns: &[(usize, f64)], pivot: [f64; 3]) -> Option<Bounds> {
        let a = turns_map(turns, pivot);
        let scene = self.view.pick_scene()?;
        if let Some(mesh) = scene.solid_mesh(part) {
            Bounds::of(mesh.vertices().iter().map(|v| apply(&a, [v.x, v.y, v.z])))
        } else {
            let d = scene.drawing(part)?;
            Bounds::of(
                d.lines
                    .iter()
                    .flatten()
                    .map(|p| apply(&a, p.map(f64::from))),
            )
        }
    }

    /// *Move / turn*: starts the mode on the selected part. Nothing is sent.
    pub(crate) fn start_move_turn(&mut self) {
        let Ok(t) = self.move_turn_why_not() else {
            return;
        };
        let Some(start_box) = self.turned_box(&t.part, &[], [0.0; 3]) else {
            return;
        };
        let pivot = start_box.center().map(tf::on_grid);
        // The handles a drawing can take: the engine's rule, asked for a turn about each axis.
        let mut allowed = [true; 6];
        for (k, a) in ["x", "y", "z"].into_iter().enumerate() {
            let probe = json!({ "turn": { "axis": a, "degrees": TURN_SNAP, "about": pivot } });
            if let Some(slot) = allowed.get_mut(3 + k) {
                *slot = t.refusal(&probe).is_none();
            }
        }
        let start = self.part_transform_value(&t.part);
        self.move_turn = Some(MoveTurnMode {
            part: t.part.clone(),
            setup: t.setup.clone(),
            drawing: t.drawing,
            start,
            pivot,
            turns: Vec::new(),
            offset: [0.0; 3],
            active: None,
            allowed,
            turned: Some(start_box),
            note: None,
        });
        self.repaint = true;
    }

    /// The part's `transform` as the job states it (`null` without one).
    fn part_transform_value(&self, part: &str) -> Value {
        let Some(j) = self.ws.job.as_ref() else {
            return Value::Null;
        };
        j.position("parts", part)
            .and_then(|i| j.job["parts"].get(i))
            .and_then(|p| p.get("transform"))
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Ends the mode; nothing is sent.
    pub(crate) fn end_move_turn(&mut self) {
        if self.move_turn.take().is_some() {
            self.view.set_moving(None);
            self.repaint = true;
        }
    }

    /// Before the 3D view is drawn: the mode ends when its part is no longer the selected one,
    /// can no longer be moved, or its transform changed; otherwise the view draws its handles
    /// and the ghost.
    pub(crate) fn sync_move_turn(&mut self) {
        let Some(m) = &self.move_turn else {
            self.view.set_moving(None);
            return;
        };
        let selected = matches!(&self.ws.selection, Selection::Part(id) if *id == m.part);
        let target = self.arrange_target();
        let same = target
            .as_ref()
            .is_ok_and(|t| t.part == m.part && t.setup == m.setup);
        let unchanged = self.part_transform_value(&m.part) == m.start;
        let shown = self.view.pick_scene().is_none_or(|s| s.has_part(&m.part));
        if !(selected && same && unchanged && shown) {
            self.end_move_turn();
            return;
        }
        let ghost = (m.pending() || m.active.is_some()).then(|| m.ghost());
        let snap = match m.active.map(|a| a.snap) {
            Some(Snap::Stock { axis, at, .. }) => Some(SnapMark { axis, at }),
            _ => None,
        };
        let spec = MoveSpec {
            part: m.part.clone(),
            centre: m.centre(),
            allowed: m.allowed,
            ghost,
            snap,
        };
        self.view.set_moving(Some(spec));
    }

    /// The keys of the mode, before any shortcut: Escape ends it.
    pub(crate) fn move_turn_keys(&mut self, ctx: &egui::Context) {
        if self.move_turn.is_none() || ctx.text_edit_focused() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.end_move_turn();
        }
    }

    /// After the 3D view is drawn: a handle's drag as it stands, snapped; let go, it joins the
    /// steps.
    pub(crate) fn move_turn_drags(&mut self) {
        let Some(d) = self.view.take_handle_drag() else {
            return;
        };
        let units = self.units();
        let mpp = self.view.mm_per_point().unwrap_or(1.0);
        let stock = match self.view.state() {
            ViewState::Ready(l) => l.stock,
            _ => None,
        };
        let Some(m) = self.move_turn.as_mut() else {
            return;
        };
        if !m.allowed.get(d.handle.index()).copied().unwrap_or(false) {
            return;
        }
        let (value, snap) = match d.handle {
            Handle::Move(k) => m.snap_move(k, d.amount, d.free, mpp, units, stock),
            Handle::Turn(_) => MoveTurnMode::snap_turn(d.amount, d.free),
        };
        let active = Some(Active {
            handle: d.handle,
            value,
            snap,
        });
        if m.active != active {
            m.active = active;
            self.repaint = true;
        }
        if !d.done {
            return;
        }
        let turned = matches!(d.handle, Handle::Turn(_));
        let committed = m.commit();
        m.note = committed.err();
        if turned {
            let (part, turns, pivot) = (m.part.clone(), m.turns.clone(), m.pivot);
            let b = self.turned_box(&part, &turns, pivot);
            if let Some(m) = self.move_turn.as_mut() {
                m.turned = b;
            }
        }
        self.repaint = true;
    }

    /// *Done*: the steps, one `part.transform`, and the mode ends; or why nothing was sent.
    fn move_turn_done(&mut self) -> Result<(), String> {
        let m = self.move_turn.as_ref().ok_or("Not moving")?;
        if !m.pending() {
            return Err("Drag a handle first".to_owned());
        }
        let t = self.arrange_target()?;
        if t.part != m.part || t.setup != m.setup {
            return Err("Select the part again".to_owned());
        }
        if self.busy() || self.view_stale {
            return Err("The 3D view is being updated: press Done again".to_owned());
        }
        // The steps are in the frame the view shows; they must name the same one.
        if self.shown_frame(&t.part)? != t.setup {
            return Err("The 3D view is being updated: press Done again".to_owned());
        }
        let steps = m.steps();
        // A drawing's step the engine would refuse is never sent.
        if let Some(why) = steps.iter().find_map(|s| t.refusal(s)) {
            return Err(why);
        }
        self.transform_part_steps(&t, steps);
        self.end_move_turn();
        Ok(())
    }

    /// The banner over the top of the 3D view's canvas while the mode is on: the part, what is
    /// pending, how the drag under way snaps, why the last drag or *Done* did nothing, *Done*
    /// and *Cancel*.
    pub(crate) fn move_turn_banner_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(m), Some(canvas)) = (&self.move_turn, self.view.canvas()) else {
            return;
        };
        let units = self.units();
        let headline = format!(
            "Move / turn {}: drag an arrow to move it, a ring to turn it",
            m.part
        );
        let summary = m.summary(units);
        let snap = m.active.map(|a| a.snap.words(units));
        let note = m.note.clone();
        let pending = m.pending();
        let inner = canvas.shrink(theme::space::M);
        let triad = crate::view3d::triad_rect(canvas);
        let filter = crate::view3d::filter_rect(canvas);
        let left = inner.left().max(triad.right() + theme::space::M);
        let right = inner.right().min(filter.left() - theme::space::M);
        let room = (right - left).max(0.0);
        let width = room.min(560.0);
        let x = left + (room - width) / 2.0;
        let builder = egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                egui::pos2(x, inner.top()),
                egui::pos2(x + width, inner.bottom()),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min));
        let (mut done, mut cancel) = (false, false);
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
            let frame = theme::group_frame()
                .fill(theme::color::RIBBON)
                .stroke(egui::Stroke::new(1.0, theme::color::ACCENT_STROKE));
            frame.show(ui, |ui| {
                ui.set_width((ui.max_rect().width() - 2.0 * theme::space::L).max(0.0));
                ui.horizontal(|ui| {
                    theme::icon(
                        ui,
                        crate::icons::Icon::MoveTurn,
                        theme::size::ICON,
                        theme::color::ACCENT_HIGHLIGHT,
                    );
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&headline)
                                    .color(theme::color::HEADING)
                                    .size(theme::size::BODY),
                            )
                            .wrap()
                            .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(KEYS);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&summary).color(theme::color::TEXT),
                            )
                            .wrap(),
                        );
                        theme::hint(
                            ui,
                            snap.unwrap_or_else(|| {
                                "Hold Ctrl (⌘) to drag without snapping; Escape or Cancel \
                                 changes nothing"
                                    .to_owned()
                            }),
                        );
                        if let Some(n) = &note {
                            theme::status(ui, theme::Severity::Warning, n.as_str())
                                .on_hover_text(n.as_str());
                        }
                    });
                });
                ui.horizontal(|ui| {
                    let d = ui
                        .add_enabled(
                            pending,
                            ActionButton::new("Done")
                                .named(DONE)
                                .icon(crate::icons::Icon::Verified)
                                .primary(),
                        )
                        .on_hover_text(
                            "Applies the move and the turns to the part as one change, one \
                             undo step (runs part.transform)",
                        )
                        .on_disabled_hover_text("Drag a handle first, or Cancel");
                    done = d.clicked();
                    let c = ui
                        .add(ActionButton::new("Cancel").named(CANCEL))
                        .on_hover_text("Ends moving; the part stays as it is (Escape)");
                    cancel = c.clicked();
                });
            });
        });
        if done {
            if let Err(why) = self.move_turn_done()
                && let Some(m) = &mut self.move_turn
            {
                m.note = Some(why);
            }
            self.repaint = true;
        }
        if cancel {
            self.end_move_turn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode() -> MoveTurnMode {
        MoveTurnMode {
            part: "block".into(),
            setup: Some("top".into()),
            drawing: false,
            start: Value::Null,
            pivot: [50.0, 30.0, -10.0],
            turns: Vec::new(),
            offset: [0.0; 3],
            active: None,
            allowed: [true; 6],
            turned: Some(Bounds {
                min: [0.0, 0.0, -20.0],
                max: [100.0, 60.0, 0.0],
            }),
            note: None,
        }
    }

    #[test]
    fn the_grid_is_one_two_or_five_of_a_decade_on_the_engines_grid() {
        // 12 points of 0.1 mm are 1.2 mm: the grid is 2 mm.
        assert_eq!(grid_step(0.1, Units::Mm), 2.0);
        assert_eq!(grid_step(0.05, Units::Mm), 1.0);
        assert_eq!(grid_step(1e-6, Units::Mm), 0.001);
        assert_eq!(grid_step(3.0, Units::Mm), 50.0);
        // Inches: 0.05 in = 1.27 mm, 0.1 in = 2.54 mm.
        assert_eq!(grid_step(0.1, Units::Inch), 1.27);
        assert_eq!(grid_step(0.2, Units::Inch), 2.54);
        // Each is a whole number of 0.0001 mm.
        for mpp in [1e-5, 0.003, 0.07, 0.5, 9.0] {
            for u in Units::ALL {
                let s = grid_step(mpp, u) * 1e4;
                assert_eq!(s, s.round(), "{mpp} {u:?}");
            }
        }
        // Multiples land on decimals as typed.
        assert_eq!(to_step(0.29, 0.1), 0.3);
        assert_eq!(to_step(-7.4, 2.54), -7.62);
    }

    #[test]
    fn a_move_snaps_to_the_stock_near_it_and_to_the_grid_otherwise() {
        let m = mode();
        let stock = Some(Bounds {
            min: [-5.0, -5.0, -25.0],
            max: [125.0, 65.0, 0.0],
        });
        // 0.1 mm per point: the stock snaps within 1 mm, the grid is 2 mm.
        // The part's left side (0) to the stock's left side (−5).
        let (v, s) = m.snap_move(0, -4.3, false, 0.1, Units::Mm, stock);
        assert_eq!(v, -5.0);
        assert_eq!(
            s,
            Snap::Stock {
                axis: 0,
                part: Side::Low,
                stock: Side::Low,
                at: -5.0
            }
        );
        // The part's middle (50) to the stock's middle (60).
        let (v, s) = m.snap_move(0, 9.4, false, 0.1, Units::Mm, stock);
        assert_eq!(v, 10.0);
        assert!(matches!(
            s,
            Snap::Stock {
                part: Side::Middle,
                stock: Side::Middle,
                ..
            }
        ));
        // Far from any: the grid.
        let (v, s) = m.snap_move(0, 3.3, false, 0.1, Units::Mm, stock);
        assert_eq!((v, s), (4.0, Snap::Grid { step: 2.0 }));
        // Free: the engine's grid only.
        let (v, s) = m.snap_move(0, 3.123_456, true, 0.1, Units::Mm, stock);
        assert_eq!((v, s), (3.1235, Snap::Free));
        // From a move so far: the total snaps.
        let mut m = mode();
        m.offset = [4.0, 0.0, 0.0];
        let (v, _) = m.snap_move(0, 3.1, false, 0.1, Units::Mm, None);
        assert_eq!(v, 8.0);
    }

    #[test]
    fn turns_snap_add_up_and_drop_a_whole_turn() {
        assert_eq!(MoveTurnMode::snap_turn(97.0, false), (90.0, Snap::Angle));
        assert_eq!(MoveTurnMode::snap_turn(-23.0, false), (-30.0, Snap::Angle));
        assert_eq!(MoveTurnMode::snap_turn(12.3456, true), (12.35, Snap::Free));
        let mut m = mode();
        let turn = |m: &mut MoveTurnMode, k: usize, value: f64| {
            m.active = Some(Active {
                handle: Handle::Turn(k),
                value,
                snap: Snap::Angle,
            });
            m.commit().unwrap();
        };
        turn(&mut m, 2, 90.0);
        turn(&mut m, 2, 90.0);
        assert_eq!(m.turns, [(2, 180.0)]);
        turn(&mut m, 0, 45.0);
        assert_eq!(m.turns, [(2, 180.0), (0, 45.0)]);
        turn(&mut m, 0, 315.0);
        assert_eq!(m.turns, [(2, 180.0)]);
        turn(&mut m, 2, 270.0);
        assert_eq!(m.turns, [(2, 90.0)]);
        // Steps: the turns about the pivot, then the move.
        m.offset = [10.0, 0.0, -2.5];
        assert_eq!(
            m.steps(),
            [
                json!({ "turn": { "axis": "z", "degrees": 90, "about": [50.0, 30.0, -10.0] } }),
                json!({ "move": { "by": [10.0, 0.0, -2.5] } }),
            ]
        );
        assert_eq!(
            m.summary(Units::Mm),
            "Move X +10 mm, Y 0 mm, Z -2.5 mm; turn 90° about Z"
        );
        // The ghost: a quarter turn about the pivot, then the move, exactly.
        assert_eq!(
            m.ghost(),
            [
                [0.0, -1.0, 0.0, 90.0],
                [1.0, 0.0, 0.0, -20.0],
                [0.0, 0.0, 1.0, -2.5]
            ]
        );
    }

    #[test]
    fn too_many_turns_are_refused() {
        let mut m = mode();
        for i in 0..MAX_TURNS {
            m.active = Some(Active {
                handle: Handle::Turn(i % 2),
                value: 15.0,
                snap: Snap::Angle,
            });
            m.commit().unwrap();
        }
        m.active = Some(Active {
            handle: Handle::Turn(2),
            value: 15.0,
            snap: Snap::Angle,
        });
        assert!(m.commit().is_err());
        assert_eq!(m.turns.len(), MAX_TURNS);
        // With the move, at most `part.transform`'s steps.
        m.offset = [1.0, 0.0, 0.0];
        assert_eq!(m.steps().len(), pathcraft_engine::commands::part::MAX_STEPS);
    }
}
