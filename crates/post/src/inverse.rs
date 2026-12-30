//! Inverse-time feed (`G93`) for the feed moves of a `Simultaneous` block that turn a rotary
//! joint (architecture §12.1, "Feed (D67)"; gcode.md §2 item 15).
//!
//! Source: RS274NGC's inverse-time feed mode as LinuxCNC documents it (LC-G: in `G93` an F on
//! every G1/G2/G3 line says the move takes 1/F minutes, and `G94` forgets F); the length of a
//! joint-linear move's tip path, the integral of its speed `|A + s·B|` (below), by Gauss–Legendre
//! quadrature (Abramowitz and Stegun, "Handbook of Mathematical Functions", 1964, §25.4.29 and
//! Table 25.4, the five-point rule).
//!
//! **What is written.** Each line `M7.10`'s parts give (`simultaneous::parts`) is a `G1` with
//! the linear and the rotary words and `F = f / L`: `f` the IR's tip feed (mm/min), `L` the
//! length (mm) of the tip's path in the workpiece frame as the controller moves the joints
//! linearly between the written values, so the line takes `L / f` minutes and the tip's
//! average speed on it is `f` (D67; the oracle judges a move's average speed). `G93` comes on a
//! line of its own before the first such line of a run; the next feed move without rotary
//! motion writes `G94` first and its F again (`Writer::feed_word`), and a file never ends in
//! `G93`. F has `decimals.feed_inverse` places and is written on every line.
//!
//! **Rounding.** A line whose written F differs from `f / L` by more than [`ROUNDING_LIMIT`] of
//! it is cut into `2^k` equal parts in joint space, the fewest that bring every part within it:
//! each part's F is about `2^k` times the line's, so the grid's half step is a smaller share of
//! it. The parts' end points lie on the controller's own path between the written values, so
//! the path does not change; each is rounded to the grid as every written point is, within the
//! rounding budget M7.10 kept for it.
//!
//! **The tip's path.** With one part-side rotary joint of direction `d` through `c`, the tip is
//! `p(s) = c + R(−a(s))·(x(s) − c)`, `x` the linear joints' tip at angle 0 and `a` the angle,
//! both linear in `s` (`kin::joint_move`). Its speed is `|Δx − Δa · d × (x(s) − c)|`, the norm of
//! an affine vector `A + s·B` (a rotation keeps lengths): smooth, so the quadrature over
//! [`PIECES`] equal pieces is exact to far below the grid at the lengths the post writes (tests
//! against a dense polyline).
//!
//! **Limits.** For the line as written, each joint's rate (its travel over the line's minutes,
//! `kin::joint_rates`) stays within its `max_feed`, and the linear axes' speed within the
//! machine's `max_cut`; a line past either is `feed_limit`, naming the joint. The post never
//! lowers a feed: linking does, with `feed_limited` (§12.1). Linking lowers a feed to a limit
//! exactly, and the written line differs from the exact one by its rounding (the joints' words
//! on their grid, F on its own): where the nearest F would put the written line past a limit,
//! the post writes the grid value at or below the F that meets the limit ([`limit_f`]), which
//! is a rounding of F like any other and held to [`ROUNDING_LIMIT`] like it. A line that needs
//! more than that is the error.

use super::MoveCtx;
use super::PostError;
use super::Writer;
use super::code;
use super::err;
use super::kin_error;
use super::simultaneous;
use pathcraft_geom::m;
use pathcraft_kin::Joints;

/// The largest share of `f / L` by which a written inverse-time F may differ from it before
/// the line is cut in parts (architecture §12.1, D67: 0.5 %).
pub const ROUNDING_LIMIT: f64 = 0.005;

/// The equal pieces the quadrature of a line's tip path takes.
const PIECES: usize = 16;

/// The five-point Gauss–Legendre rule on [-1, 1]: nodes and weights (A&S Table 25.4).
const GAUSS: [(f64, f64); 5] = [
    (0.0, 0.568_888_888_888_888_9),
    (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
    (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
    (-0.906_179_845_938_664, 0.236_926_885_056_189_1),
    (0.906_179_845_938_664, 0.236_926_885_056_189_1),
];

/// `q` as the dialect writes it: the linear joints rounded to the output grid, the rotary joint
/// to `decimals.deg` places.
fn written(c: &MoveCtx<'_>, q: &Joints) -> Result<Joints, PostError> {
    let r = c
        .rotary
        .as_ref()
        .map(|r| r.index)
        .ok_or_else(|| err(code::INVALID_IR, "inverse-time feed in a table setup"))?;
    let mut v = q.0.clone();
    for (i, x) in v.iter_mut().enumerate() {
        let w = if i == r {
            super::rounded(*x * 180.0 / m::PI, c.d.decimals.deg).map(|d| d * m::PI / 180.0)
        } else {
            super::rounded(*x * c.k, c.dec).map(|d| d / c.k)
        };
        *x = w.ok_or_else(|| err(code::INVALID_IR, "a joint value is not finite"))?;
    }
    Ok(Joints(v))
}

/// The length (mm) of the tip's path, in the workpiece frame, of the joint-linear move from `a`
/// to `b` (module docs, "The tip's path").
pub fn path_length(c: &MoveCtx<'_>, a: &Joints, b: &Joints) -> Result<f64, PostError> {
    let j = simultaneous::Joint::of(c)?;
    let angle = |q: &Joints| q.0.get(j.index).copied().unwrap_or(f64::NAN);
    // The linear joints' tip at angle 0: the workpiece frame and the operation frame agree.
    let at_zero = |q: &Joints| -> Result<pathcraft_geom::Vec3, PostError> {
        let mut z = q.clone();
        if let Some(slot) = z.0.get_mut(j.index) {
            *slot = 0.0;
        }
        Ok(pathcraft_kin::fk(c.chain, &z).map_err(kin_error)?.p)
    };
    let (x0, x1) = (at_zero(a)?, at_zero(b)?);
    let dx = x1 - x0;
    let da = angle(b) - angle(a);
    let lin = dx - j.dir.cross(x0 - j.pivot) * da;
    let quad = j.dir.cross(dx) * (-da);
    let mut length = 0.0;
    let h = 1.0 / PIECES as f64;
    for piece in 0..PIECES {
        let mid = (piece as f64 + 0.5) * h;
        for (node, weight) in GAUSS {
            let s = mid + node * h / 2.0;
            length += weight * h / 2.0 * (lin + quad * s).length();
        }
    }
    if !length.is_finite() {
        return Err(err(code::INVALID_IR, "the move's length is not finite"));
    }
    Ok(length)
}

/// The written F of a line of length `length` at tip feed `f`, and the share by which it
/// differs from the exact one.
fn inverse_f(c: &MoveCtx<'_>, f: f64, length: f64) -> (Option<String>, f64) {
    let exact = f / length;
    let places = c.d.decimals.feed_inverse;
    match (
        super::fmt_fixed(exact, places),
        super::rounded(exact, places),
    ) {
        (Some(s), Some(r)) if exact.is_finite() && exact > 0.0 => {
            (Some(s), (r - exact).abs() / exact)
        }
        _ => (None, f64::INFINITY),
    }
}

/// Writes the parts of a feed move that turns the rotary joint (from `prev`, every value
/// exact) in inverse time (module docs). A dialect without verified `G93` is `unsupported`.
pub fn feed_parts(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    prev: &Joints,
    parts: &[Joints],
    f: f64,
) -> Result<(), PostError> {
    let Some(r) = &c.rotary else {
        return Err(err(code::INVALID_IR, "a turning move in a table setup"));
    };
    if !c.d.rotary.as_ref().is_some_and(|o| o.inverse_time) {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "a feed move that turns rotary axis {} needs inverse-time feed (G93), and \
                 dialect {} does not write it yet: its G93 is enabled once checked on the \
                 controller (gcode.md §2 item 15, roadmap M7.2)",
                r.letter, c.d.id
            ),
        ));
    }
    let mut from = prev.clone();
    for q in parts {
        let (w0, w1) = (written(c, &from)?, written(c, q)?);
        let length = path_length(c, &w0, &w1)?;
        // The fewest halvings that bring the rounding of F within the limit, if the halves were
        // equal; each half is checked again below.
        let mut n: usize = 1;
        loop {
            if length > 0.0 && inverse_f(c, f, length / n as f64).1 <= ROUNDING_LIMIT {
                break;
            }
            n = n.saturating_mul(2);
            if n > crate::arc::MAX_PIECES || length <= 0.0 {
                return Err(err(
                    code::UNSUPPORTED,
                    format!(
                        "a line of the move whose tip travels {length} mm at {f} mm/min cannot be \
                         written with an inverse-time F within {}% of its exact value",
                        ROUNDING_LIMIT * 100.0
                    ),
                ));
            }
        }
        let mut at = w0;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let end = if i == n {
                q.clone()
            } else {
                Joints(
                    from.0
                        .iter()
                        .zip(&q.0)
                        .map(|(a, b)| a + (b - a) * t)
                        .collect(),
                )
            };
            let w = written(c, &end)?;
            write_line(c, out, r.index, r.letter, &at, &w, &end, f)?;
            at = w;
        }
        from = q.clone();
    }
    Ok(())
}

/// One `G93` line from the written values `w0` to `w1` (`exact` is `w1` before rounding).
#[allow(clippy::too_many_arguments)]
fn write_line(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    index: usize,
    letter: char,
    w0: &Joints,
    w1: &Joints,
    exact: &Joints,
    f: f64,
) -> Result<(), PostError> {
    let length = path_length(c, w0, w1)?;
    let angle = exact
        .0
        .get(index)
        .copied()
        .ok_or_else(|| err(code::INVALID_IR, "no value for the rotary joint"))?;
    let word = simultaneous::angle_word(c, index, angle)?;
    let xyz = c.xyz(exact);
    let mut words = out.axes(&[('X', xyz[0]), ('Y', xyz[1]), ('Z', xyz[2])], false)?;
    if out.last.get(&letter) != Some(&word) {
        words.push_str(&format!(" {letter}{word}"));
        out.last.insert(letter, word);
    }
    // A part that rounds to no change writes nothing; the tool does not move.
    if words.is_empty() {
        return Ok(());
    }
    let (fs, share) = inverse_f(c, f, length);
    let Some(fs) = fs.filter(|_| share <= ROUNDING_LIMIT) else {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "a line whose tip travels {length} mm at {f} mm/min gets an inverse-time F \
                 {:.1}% off its exact value, more than {}%",
                share * 100.0,
                ROUNDING_LIMIT * 100.0
            ),
        ));
    };
    let nearest = super::rounded(f / length, c.d.decimals.feed_inverse).unwrap_or(f64::NAN);
    // The nearest F, or the grid value at or below the limits' where the nearest passes them
    // and that one is within the rounding limit too (module docs, "Limits").
    let (fs, written_f) = match limit_f(c, w0, w1)? {
        Some(cap) if nearest > cap * (1.0 + simultaneous::PART_SLACK) => {
            match grid_at_or_below(cap, c.d.decimals.feed_inverse) {
                Some((s, v))
                    if v > 0.0 && ((v - f / length).abs() / (f / length)) <= ROUNDING_LIMIT =>
                {
                    (s, v)
                }
                _ => (fs, nearest),
            }
        }
        _ => (fs, nearest),
    };
    let minutes = 1.0 / written_f;
    check_rates(c, w0, w1, minutes, &fs)?;
    if !out.inverse {
        out.line("G93".to_owned())?;
        out.inverse = true;
    }
    // F on every line in inverse time; `G94` forgets it (`Writer::feed_word`).
    out.feed = None;
    let sw = out.s_word();
    out.line(format!("G1{words} F{fs}{sw}"))
}

/// The largest inverse-time F (1/min) at which the line from `w0` to `w1` as written keeps
/// every joint within its `max_feed` and the linear axes within `max_cut`; `None` for a line
/// that moves nothing.
fn limit_f(c: &MoveCtx<'_>, w0: &Joints, w1: &Joints) -> Result<Option<f64>, PostError> {
    // The rates of the line taking one minute: at F they are F times these.
    let rates = pathcraft_kin::joint_rates(c.chain, w0, w1, 1.0).map_err(kin_error)?;
    let mut cap = f64::INFINITY;
    if let Some((_, ratio)) = pathcraft_kin::rate_ratio(c.chain, &rates).map_err(kin_error)?
        && ratio > 0.0
    {
        cap = cap.min(1.0 / ratio);
    }
    let linear = [c.ix, c.iy, c.iz]
        .iter()
        .map(|&i| {
            let d = w1.0.get(i).copied().unwrap_or(0.0) - w0.0.get(i).copied().unwrap_or(0.0);
            d * d
        })
        .sum::<f64>()
        .sqrt();
    if linear > 0.0 {
        cap = cap.min(c.m.feeds.max_cut / linear);
    }
    Ok((cap.is_finite() && cap > 0.0).then_some(cap))
}

/// The largest value with `places` decimals that is at most `x`, as written and as read back.
fn grid_at_or_below(x: f64, places: usize) -> Option<(String, f64)> {
    let step = (0..places.min(12)).fold(1.0, |s, _| s / 10.0);
    let steps = (x / step).floor();
    // The product's round-off can land a step above `x`: then the step below it.
    [steps, steps - 1.0].into_iter().find_map(|k| {
        let s = super::fmt_fixed(k * step, places)?;
        let v: f64 = s.parse().ok()?;
        (v <= x).then_some((s, v))
    })
}

/// The joint rates of the line as written within each joint's `max_feed`, and the linear axes'
/// speed within `max_cut` (module docs, "Limits").
fn check_rates(
    c: &MoveCtx<'_>,
    w0: &Joints,
    w1: &Joints,
    minutes: f64,
    fs: &str,
) -> Result<(), PostError> {
    let rates = pathcraft_kin::joint_rates(c.chain, w0, w1, minutes).map_err(kin_error)?;
    if let Some((i, ratio)) = pathcraft_kin::rate_ratio(c.chain, &rates).map_err(kin_error)?
        && ratio > 1.0 + simultaneous::PART_SLACK
    {
        let (name, max, unit) = c
            .chain
            .joints()
            .get(i)
            .map(|j| {
                (
                    j.name.as_str(),
                    j.max_feed,
                    if j.is_rotary() { "°/min" } else { "mm/min" },
                )
            })
            .unwrap_or(("?", f64::NAN, ""));
        return Err(err(
            code::FEED_LIMIT,
            format!(
                "G93 F{fs} moves joint {name} at {:.1} {unit}, above its max_feed {max} {unit}; \
                 linking lowers such a feed (feed_limited)",
                rates.get(i).copied().unwrap_or(f64::NAN)
            ),
        ));
    }
    let linear = [c.ix, c.iy, c.iz]
        .iter()
        .map(|&i| {
            let d = w1.0.get(i).copied().unwrap_or(0.0) - w0.0.get(i).copied().unwrap_or(0.0);
            d * d
        })
        .sum::<f64>()
        .sqrt()
        / minutes;
    let max = c.m.feeds.max_cut;
    if linear.is_nan() || linear > max * (1.0 + simultaneous::PART_SLACK) {
        return Err(err(
            code::FEED_LIMIT,
            format!(
                "G93 F{fs} moves the linear axes at {linear:.1} mm/min, above the machine's \
                 max_cut {max} mm/min"
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
