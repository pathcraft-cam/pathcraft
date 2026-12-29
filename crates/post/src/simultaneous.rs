//! Moves of a `Simultaneous` block that turn the rotary joint (architecture §4, §12.1): the
//! joint values the post writes for them, and the check that the path the controller follows
//! stays within the dialect's `linearize_tol` of the IR's path.
//!
//! Source: the deviation bound of a joint-linear move with one part-side rotary joint,
//! `pathcraft_kin::joint_move` (the error of linear interpolation in its integral form, Burden
//! and Faires, "Numerical Analysis", 9th ed., §3.1); the sagitta of a circular arc's chord,
//! `r·(1 − cos(φ/2)) ≤ r·φ²/8` (elementary geometry); the rotation of a vector about a unit
//! axis and its derivative, Murray, Li and Sastry, "A Mathematical Introduction to Robotic
//! Manipulation" (1994), §2.2.
//!
//! **What the controller does.** It moves every joint linearly from the written values of one
//! line to those of the next (gcode.md §2 item 15). The IR's move `P(s)`, `s` from 0 to 1, is
//! a line (the tip straight, the axis along its great circle) or an arc (a rigid turn about the
//! line through `center` along `normal`, which `ir::validate_on_chain` holds to the joint's
//! direction `d` when the axis turns). On the chains the post writes (one part-side joint
//! across the tool axis, `rotary_setup`) every reachable axis is perpendicular to `d`, so the
//! joint's angle at `P(s)` is `a(s) = a₀ + s·Δa` on either shape.
//!
//! **Parts.** The move is cut into `n` equal parts of `s`. Each written end point is the
//! inverse kinematics of `P(k/n)`: the tip of the IR's path, the tool axis of the angle
//! `a(k/n)`. Between two of them the controller's tip leaves the chord by at most
//! `(Δa_k²·ρ + 2·|Δa_k|·|Δx_k⊥|)/8` (`kin::RotaryMove::deviation_bound`), `Δa_k = Δa/n`. The
//! linear values are `x(s) = c + R(a(s))·(p(s) − c)`, so `|x'⊥| ≤ |p'⊥| + |Δa|·ρ` and the
//! part travels `|Δx_k⊥| ≤ (L⊥ + |Δa|·ρ)/n` across the axis, `L⊥` being the length of the
//! IR tip's path across it. The chord of a part lies on the IR's line, or within the sagitta
//! `S/n²`, `S = r·Δa²/8`, of its arc. So the part leaves the IR's path by at most `B/n²` with
//! `B = (Δa²·ρ + 2·|Δa|·(L⊥ + |Δa|·ρ))/8 + S`, and the fewest parts are `⌈√(B / t)⌉`: a
//! closed form (architecture §10), never a search. `ρ` is the most the IR's tip lies from the
//! joint's axis on the move: at an end of a line (its distance is convex), at most `e + r` on
//! an arc whose line lies `e` from the axis.
//!
//! **One line.** An arc about the joint's own axis is the joint's turn plus a travel along the
//! axis: `x(s)` is linear, and one line follows it exactly. For an arc whose line lies `e`
//! from the axis, `x(s)` is that linear part plus a turning vector of length `e`, so the line
//! leaves it by at most `2·e`; the arc is one line when `2·e` and the rounding stay within the
//! tolerance, and parts otherwise.
//!
//! **Rounding.** The controller starts each line at the previous line's written values and
//! ends at this line's. Rounding X, Y and Z moves a written end by at most half the grid's
//! diagonal, `l = √3/2 · 10^-dec` mm, and the angle by half its step, `δ = 0.0005°` at three
//! places, which moves a point at `ρ + l` from the axis by `(ρ + l)·δ`. Both ends' errors are
//! interpolated linearly along the line in joint space, so the written path lies within
//! `l + (ρ + l)·δ` of the exact one. That budget comes first; the parts get `t`, what is left
//! of `linearize_tol`, and a move with nothing left is an error (architecture §12.1). At
//! 0.002 mm that is every turning move in inch output (4 places: `l` = 0.0022 mm) and, in mm at
//! 3 places, a tip more than about 130 mm from the axis; whether to keep that is owner question
//! D146 (#167).

use super::MoveCtx;
use super::PostError;
use super::WpArc;
use super::code;
use super::err;
use super::kin_error;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::Move;
use pathcraft_ir::Shape;
use pathcraft_kin::JointKind;
use pathcraft_kin::Joints;
use pathcraft_kin::Range;

/// The most parts one move is cut into: the chord count the post allows an arc
/// (`arc::MAX_PIECES`).
const MAX_PARTS: usize = crate::arc::MAX_PIECES;

/// The relative slack of a part's own check against what is left of the tolerance
/// (`check_part`): the round-off of computing the same bound twice, once from the move's
/// values and once from the part's joint values; the feed check's slack (`MoveCtx::feed`).
pub(crate) const PART_SLACK: f64 = 1e-9;

/// The slack (radians) of the range check of a written angle (`angle_word`): `kin::ik`'s own
/// slack at a limited joint's range ends, so an angle `ik` accepts at an end and written there
/// exactly is not refused for round-off.
const RANGE_SLACK_RAD: f64 = 1e-9;

/// The IR's tip at a fraction of its move.
type Tip = Box<dyn Fn(f64) -> Vec3>;

/// The rotary joint of the setup: its index, its direction and a point of its axis.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Joint {
    pub index: usize,
    pub dir: Vec3,
    pub pivot: Vec3,
}

impl Joint {
    pub fn of(c: &MoveCtx<'_>) -> Result<Joint, PostError> {
        let r = c
            .rotary
            .as_ref()
            .ok_or_else(|| err(code::INVALID_IR, "a rotary move in a table setup"))?;
        match c.chain.joints().get(r.index) {
            Some(j) => match j.kind {
                JointKind::Rotary { pivot, .. } => Ok(Joint {
                    index: r.index,
                    dir: j.dir.get(),
                    pivot,
                }),
                JointKind::Linear { .. } => {
                    Err(err(code::INVALID_IR, "the rotary joint is not rotary"))
                }
            },
            None => Err(err(code::INVALID_IR, "no rotary joint")),
        }
    }

    /// The part of `v` across the joint's axis.
    fn across(&self, v: Vec3) -> Vec3 {
        v - self.dir * v.dot(self.dir)
    }

    /// The distance of point `p` from the joint's axis.
    pub fn distance(&self, p: Vec3) -> f64 {
        self.across(p - self.pivot).length()
    }
}

/// Ten to the minus `places`.
fn step(places: usize) -> f64 {
    let mut s = 1.0;
    for _ in 0..places {
        s /= 10.0;
    }
    s
}

/// The most rounding the written words add to the path of a move whose tip stays within `rho`
/// of the joint's axis (module docs, "Rounding"), mm.
pub fn rounding(c: &MoveCtx<'_>, rho: f64) -> f64 {
    let linear = rounding_linear(c);
    linear + (rho + linear) * rounding_angle(c)
}

/// What is left of the dialect's `linearize_tol` after the rounding at `rho`; an error when
/// nothing is: in inch output, whose X, Y and Z grid alone takes more, one that says to post in
/// mm; otherwise one that names `rho` and the budget.
fn budget(c: &MoveCtx<'_>, rho: f64) -> Result<f64, PostError> {
    let tol = c.d.linearize_tol;
    let linear = rounding(c, 0.0);
    let round = rounding(c, rho);
    let left = tol - round;
    if linear >= tol {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "a move that turns the rotary axis cannot be written in {} output: rounding X, Y \
                 and Z to {} places moves its path by up to {linear:.4} mm, more than the \
                 {tol} mm the written path may leave the toolpath; post this program in mm",
                match c.d.units {
                    crate::dialects::Units::Inch => "inch",
                    crate::dialects::Units::Mm => "mm",
                },
                c.dec
            ),
        ));
    }
    if left.is_nan() || left <= 0.0 {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "the tip lies up to {rho:.3} mm from the rotary axis, where rounding the words to \
                 the output grid moves the path by up to {round:.6} mm, more than the {tol} mm \
                 the written path may leave the toolpath (the budget runs out near {:.1} mm from \
                 the axis)",
                (tol - linear) / rounding_angle(c) - linear
            ),
        ));
    }
    Ok(left)
}

/// Half the step of the rotary words, radians.
fn rounding_angle(c: &MoveCtx<'_>) -> f64 {
    0.5 * step(c.d.decimals.deg) * m::PI / 180.0
}

/// Half the diagonal of the X, Y and Z grid, mm.
fn rounding_linear(c: &MoveCtx<'_>) -> f64 {
    0.5 * 3.0_f64.sqrt() * step(c.dec) / c.k
}

/// The check of a move that keeps the joint's angle in a `Simultaneous` block, where the angle
/// a turn left is written rounded: its tip moves by the rounding at its distance from the axis.
pub fn check_kept_angle(c: &MoveCtx<'_>, from: Pose, mv: &Move) -> Result<(), PostError> {
    let j = Joint::of(c)?;
    let rho = match mv.shape {
        Shape::Line => j.distance(from.p).max(j.distance(mv.to.p)),
        Shape::Arc { center, normal, .. } => {
            let n = normal.get();
            let r = (from.p - center - n * (from.p - center).dot(n)).length();
            j.distance(center) + r
        }
    };
    budget(c, rho).map(|_| ())
}

/// The joint values to write for a move of a `Simultaneous` block from `prev` (at pose `from`)
/// to `next` that turns the rotary joint: the end of each part, the last being `next` (module
/// docs).
pub fn parts(
    c: &MoveCtx<'_>,
    prev: &Joints,
    from: Pose,
    next: &Joints,
    mv: &Move,
) -> Result<Vec<Joints>, PostError> {
    let j = Joint::of(c)?;
    let angle = |q: &Joints| {
        q.0.get(j.index)
            .copied()
            .ok_or_else(|| err(code::INVALID_IR, "no value for the rotary joint"))
    };
    let (a0, a1) = (angle(prev)?, angle(next)?);
    let turn = a1 - a0;
    let to = mv.to.p;
    // The IR's tip at s, the turn's share, what the parts' count rests on.
    let (tip, rho, cross, sagitta, one_line): (Tip, f64, f64, f64, f64) = match mv.shape {
        Shape::Line => {
            let p0 = from.p;
            (
                Box::new(move |s| p0 + (to - p0) * s),
                j.distance(p0).max(j.distance(to)),
                j.across(to - p0).length(),
                0.0,
                f64::INFINITY,
            )
        }
        Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let arc = WpArc {
                from: from.p,
                to,
                center,
                normal,
                ccw,
                turns,
            };
            let (r, _, _, _) = arc.geometry();
            let e = j.distance(center);
            let a = turn.abs();
            (
                Box::new(move |s| arc.point(s)),
                e + r,
                r * a,
                r * a * a / 8.0,
                2.0 * e,
            )
        }
    };
    let left = budget(c, rho)?;
    if !(rho.is_finite() && cross.is_finite() && sagitta.is_finite()) {
        return Err(err(code::INVALID_IR, "the move is not finite"));
    }
    if one_line <= left {
        return Ok(vec![next.clone()]);
    }
    let a = turn.abs();
    let bound = (a * a * rho + 2.0 * a * (cross + a * rho)) / 8.0 + sagitta;
    let fits = |n: f64| bound / (n * n) <= left;
    let mut n = (bound / left).sqrt().ceil().max(1.0);
    // `sqrt` and the division round: the count is within one of the fewest.
    if !fits(n) {
        n += 1.0;
    }
    if !(n.is_finite() && n <= MAX_PARTS as f64 && fits(n)) {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "the move turns the rotary axis by {:.3}° and needs more than {MAX_PARTS} lines \
                 to stay within {} mm of the toolpath",
                turn * 180.0 / m::PI,
                c.d.linearize_tol
            ),
        ));
    }
    // A whole number from 1 to MAX_PARTS: the conversion is exact.
    let n = n as usize;
    let mut out = Vec::with_capacity(n);
    let mut q = prev.clone();
    for k in 1..n {
        let s = k as f64 / n as f64;
        let a = a0 + turn * s;
        let mut turned = q.clone();
        if let Some(slot) = turned.0.get_mut(j.index) {
            *slot = a;
        }
        // The tool axis of the angle, the tip of the IR's path.
        let axis = pathcraft_kin::fk(c.chain, &turned).map_err(kin_error)?.axis;
        let point = pathcraft_kin::ik(c.chain, Pose::new(tip(s), axis), &q, &[(j.index, a)])
            .map_err(kin_error)?;
        check_part(c, &q, &point, left, sagitta / (n * n) as f64, one_line)?;
        out.push(point.clone());
        q = point;
    }
    check_part(c, &q, next, left, sagitta / (n * n) as f64, one_line)?;
    out.push(next.clone());
    Ok(out)
}

/// A part's own bound (its chord's deviation from the IR's path, `kin`'s bound on its joint
/// values) within what is left of the tolerance: the count above guarantees it, so a part
/// past it is a fault of this module, reported rather than written.
fn check_part(
    c: &MoveCtx<'_>,
    from: &Joints,
    to: &Joints,
    left: f64,
    sagitta: f64,
    one_line: f64,
) -> Result<(), PostError> {
    // A single line of an arc about the axis is judged by `one_line` alone.
    if one_line <= left {
        return Ok(());
    }
    let dev = pathcraft_kin::deviation_bound(c.chain, from, to).map_err(kin_error)? + sagitta;
    if dev <= left * (1.0 + PART_SLACK) {
        return Ok(());
    }
    Err(err(
        code::INVALID_IR,
        format!(
            "a part of the move leaves the toolpath by up to {dev} mm, more than the {left} mm \
             left of {} mm after rounding",
            c.d.linearize_tol
        ),
    ))
}

/// The rotary word of a turning move: the unwrapped angle (radians) rounded to `decimals.deg`
/// places, checked as written against the joint's range.
pub fn angle_word(c: &MoveCtx<'_>, index: usize, angle: f64) -> Result<String, PostError> {
    let deg = angle * 180.0 / m::PI;
    let places = c.d.decimals.deg;
    let s = super::fmt_fixed(deg, places)
        .ok_or_else(|| err(code::INVALID_IR, "angle is not finite"))?;
    let written = super::rounded(deg, places).unwrap_or(f64::NAN) * m::PI / 180.0;
    if let Some(joint) = c.chain.joints().get(index)
        && let JointKind::Rotary {
            range: Range::Limited { min, max },
            ..
        } = joint.kind
        && !(written >= min - RANGE_SLACK_RAD && written <= max + RANGE_SLACK_RAD)
    {
        return Err(err(
            code::ENVELOPE,
            format!(
                "joint {} would be written as {s}°, outside its range {}° to {}°",
                joint.name,
                min * 180.0 / m::PI,
                max * 180.0 / m::PI
            ),
        ));
    }
    Ok(s)
}

/// Whether `angle` (radians) is on the dialect's grid of rotary words.
pub fn on_grid(c: &MoveCtx<'_>, angle: f64) -> bool {
    let deg = angle * 180.0 / m::PI;
    super::rounded(deg, c.d.decimals.deg)
        .is_some_and(|r| (r - deg).abs() <= super::ANGLE_GRID_TOL_DEG)
}

#[cfg(test)]
pub(crate) mod tests;
