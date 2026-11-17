//! Arc output: an IR arc as G2/G3 blocks in the G17 plane with incremental I/J (architecture §6,
//! gcode.md §1), checked after rounding.
//!
//! Source: the circle and the circular helix (elementary geometry); the centre-format arc of
//! RS274NGC (NISTIR 6556 §3.5.3): the controller turns about `start + (I, J)` from the start to
//! the end it is given, and checks that both lie on one circle within its tolerance; LinuxCNC
//! (LC-G) and GRBL (GR-CMD, GR-IF) read it the same way. The oracle reads the radius as linear
//! from the start radius to the end radius (`oracle/src/arc.rs`).
//!
//! **Pieces.** An arc is written as pieces of at most 90° (the safe subset allows 180°; a quarter
//! keeps the rounding effects small, below), never as a full circle and never with a P word, so
//! helices of several turns need no `P` (GRBL has none, GR-WIKI).
//!
//! **Rounding.** The controller starts each piece where the previous line left it (the rounded
//! end), and the centre and end are rounded to the output grid too. Rounding moves a written
//! line by up to half a grid diagonal (0.0007 mm at 3 decimals), which `WALL_MARGIN` absorbs. A
//! piece is written only when the path the controller follows stays as close to the IR's circle:
//! for each candidate centre on the grid near the true one (5 × 5), the radius mismatch must be
//! at most `RADIUS_MISMATCH` (gcode.md §1: 0.001 mm, below every documented tolerance) and the
//! sampled radial distance of the written path from the IR's circle at most half a grid diagonal
//! plus `FIT_EXTRA`. The best candidate wins (first in grid order on a tie, so the output is
//! deterministic). With no candidate, the piece is halved (up to `MAX_SPLITS` times), and then
//! written as chords on the circle with a sagitta of at most `SAGITTA`: they deviate to neither
//! side by more than rounding plus `SAGITTA`, so the post needs no idea which side the material
//! is on. The radial deviation of the written arc is smooth in the angle (a sinusoid of the
//! centre error plus a linear radius), so 32 samples per piece of at most 90° bound it within
//! 1e-7 mm of the true maximum at the radii the post writes as arcs.
//!
//! **Short pieces.** A piece whose written chord is under `MIN_CHORD_STEPS` output grid steps is
//! written as a line (as chords with the same sagitta bound, which is one line at the radii the
//! post writes as arcs). Rounding moves each end by up to half a grid diagonal, so on such a
//! chord it is a large part of the move, and the centre words would describe a move of a few
//! counts with a radius up to nine orders larger (`G2 X10.001 Y0 I-0.001 J-4000.002`): nothing a
//! controller's arc arithmetic should be asked to do, for a path that a line follows as well.

use pathcraft_geom::m;

/// Largest sweep of one written piece (rad).
pub const MAX_SWEEP: f64 = m::PI / 2.0;
/// Arcs below this radius (mm) are written as chords (gcode.md §1: GRBL error 33).
pub const MIN_RADIUS: f64 = 0.05;
/// Arcs above this radius (mm) are written as chords (gcode.md §1).
pub const MAX_RADIUS: f64 = 5000.0;
/// Largest difference (mm) between the written start and end radius (gcode.md §1).
pub const RADIUS_MISMATCH: f64 = 0.001;
/// What a written arc may deviate (mm) from the IR's circle beyond what rounding a line does.
pub const FIT_EXTRA: f64 = 0.0002;
/// Sagitta (mm) of the chords an arc becomes when it is not written as an arc.
pub const SAGITTA: f64 = 0.00025;
/// A piece whose written chord is shorter than this many output grid steps is written as a
/// line (module docs, "Short pieces"). The post's own output policy, not a tolerance: at 4 steps
/// the two rounded ends (up to 1.41 steps together) are at most about a third of the chord, and
/// a chord under 4 steps (0.004 mm at 3 decimals) leaves a circle of `MIN_RADIUS` or more by at
/// most c²/8r = 0.00004 mm, far below the grid.
pub const MIN_CHORD_STEPS: f64 = 4.0;
/// How often a piece that does not fit is halved before it becomes chords.
const MAX_SPLITS: u32 = 4;
/// Candidate centres: this many grid steps either side of the rounded centre, per axis.
const SEARCH: i32 = 2;
const SAMPLES: usize = 32;
/// Most pieces and chords one arc may become (AGENTS.md rule 3).
pub const MAX_PIECES: usize = 1_000_000;

const TAU: f64 = 2.0 * m::PI;

/// An arc in the controller's XY plane (joint X, Y, Z in mm), as the IR means it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaneArc {
    pub center: [f64; 2],
    pub radius: f64,
    /// Angle of the start point about the centre (rad).
    pub start_angle: f64,
    /// Total sweep (rad), above 0.
    pub sweep: f64,
    /// Counter-clockwise seen from +Z (G3), else clockwise (G2).
    pub ccw: bool,
    pub z0: f64,
    /// The exact end (the IR's), where the last piece ends.
    pub end: [f64; 3],
}

impl PlaneArc {
    fn sign(&self) -> f64 {
        if self.ccw { 1.0 } else { -1.0 }
    }

    /// The point at sweep fraction `t` (the exact end at `t` = 1).
    pub fn point(&self, t: f64) -> [f64; 3] {
        if t >= 1.0 {
            return self.end;
        }
        let a = self.start_angle + self.sign() * self.sweep * t;
        let [cx, cy] = self.center;
        [
            cx + self.radius * m::cos(a),
            cy + self.radius * m::sin(a),
            self.z0 + (self.end[2] - self.z0) * t,
        ]
    }
}

/// The signed-free sweep (rad, in (0, 2π]) from `a0` to `a1` turning counter-clockwise (`ccw`)
/// or clockwise; `full` when start and end coincide in the plane.
pub fn sweep_between(a0: f64, a1: f64, ccw: bool, full: bool) -> f64 {
    if full {
        return TAU;
    }
    let d = if ccw { a1 - a0 } else { a0 - a1 };
    let s = d.rem_euclid(TAU);
    if s <= 0.0 { TAU } else { s }
}

/// One written block of an arc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Piece {
    /// G2/G3 to `to` (on the grid) about `start + ij` (on the grid).
    Arc {
        to: [f64; 3],
        ij: [f64; 2],
        ccw: bool,
        /// The largest radius of the written piece and the angles it passes, for the envelope.
        radius: f64,
        center: [f64; 2],
        start_angle: f64,
        sweep: f64,
    },
    /// A chord to `to` (not rounded yet).
    Line { to: [f64; 3] },
}

/// How the output grid rounds a coordinate (mm in, mm out), and its step (mm).
pub struct Grid<'a> {
    pub round: &'a dyn Fn(f64) -> Option<f64>,
    pub step: f64,
}

/// The pieces that write `arc`, starting from the written position `start` (on the grid).
pub fn pieces(arc: &PlaneArc, start: [f64; 3], grid: &Grid<'_>) -> Result<Vec<Piece>, String> {
    let n = (arc.sweep / MAX_SWEEP - 1e-9).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_PIECES as f64) {
        return Err(format!(
            "an arc of {:.0}° has too many pieces",
            arc.sweep.to_degrees()
        ));
    }
    let n = n as usize;
    let mut out = Vec::new();
    let mut at = start;
    for i in 0..n {
        let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
        span(arc, &mut at, t0, t1, 0, grid, &mut out)?;
        if out.len() > MAX_PIECES {
            return Err("the arc has too many pieces".to_owned());
        }
    }
    Ok(out)
}

/// Writes the part of `arc` between sweep fractions `t0` and `t1`, from the written `at`.
fn span(
    arc: &PlaneArc,
    at: &mut [f64; 3],
    t0: f64,
    t1: f64,
    depth: u32,
    grid: &Grid<'_>,
    out: &mut Vec<Piece>,
) -> Result<(), String> {
    let target = arc.point(t1);
    if !short_chord(*at, target, grid)? {
        if let Some(p) = fit(arc, *at, target, arc.sweep * (t1 - t0), grid)? {
            if let Piece::Arc { to, .. } = p {
                *at = to;
            }
            out.push(p);
            return Ok(());
        }
        if depth < MAX_SPLITS {
            let mid = 0.5 * (t0 + t1);
            span(arc, at, t0, mid, depth + 1, grid, out)?;
            return span(arc, at, mid, t1, depth + 1, grid, out);
        }
    }
    // Chords on the circle, sagitta at most SAGITTA.
    let phi = arc.sweep * (t1 - t0);
    let step = if SAGITTA >= arc.radius {
        MAX_SWEEP
    } else {
        2.0 * m::acos(1.0 - SAGITTA / arc.radius)
    };
    let k = (phi / step).ceil().max(1.0);
    if !(k.is_finite() && k <= MAX_PIECES as f64) {
        return Err("the arc needs too many chords".to_owned());
    }
    let k = k as usize;
    for j in 1..=k {
        let t = if j == k {
            t1
        } else {
            t0 + (t1 - t0) * (j as f64 / k as f64)
        };
        let to = arc.point(t);
        out.push(Piece::Line { to });
        // The controller is where the rounded chord end is.
        let r = |v: f64| (grid.round)(v).ok_or_else(|| "a coordinate is not finite".to_owned());
        *at = [r(to[0])?, r(to[1])?, r(to[2])?];
    }
    Ok(())
}

/// Whether the written chord from `from` (on the grid) to `target` (rounded to it) is shorter
/// than `MIN_CHORD_STEPS` grid steps: counted in whole steps per axis, so exact.
fn short_chord(from: [f64; 3], target: [f64; 3], grid: &Grid<'_>) -> Result<bool, String> {
    let r = |v: f64| (grid.round)(v).ok_or_else(|| "a coordinate is not finite".to_owned());
    let steps = |a: f64, b: f64| ((a - b) / grid.step).round();
    let (dx, dy) = (steps(r(target[0])?, from[0]), steps(r(target[1])?, from[1]));
    Ok(dx * dx + dy * dy < MIN_CHORD_STEPS * MIN_CHORD_STEPS)
}

/// The best written arc from `from` (on the grid) to `target` (the IR's point), or `None` when
/// no candidate centre keeps the written path within the tolerance of the IR's circle.
fn fit(
    arc: &PlaneArc,
    from: [f64; 3],
    target: [f64; 3],
    phi: f64,
    grid: &Grid<'_>,
) -> Result<Option<Piece>, String> {
    let r = |v: f64| (grid.round)(v).ok_or_else(|| "a coordinate is not finite".to_owned());
    let to = [r(target[0])?, r(target[1])?, r(target[2])?];
    if to[0] == from[0] && to[1] == from[1] {
        return Ok(None);
    }
    let [cx, cy] = arc.center;
    let tol = grid.step * core::f64::consts::FRAC_1_SQRT_2 + FIT_EXTRA;
    let (c0x, c0y) = (r(cx)?, r(cy)?);
    let s = arc.sign();
    let mut best: Option<(f64, Piece)> = None;
    for i in -SEARCH..=SEARCH {
        for j in -SEARCH..=SEARCH {
            let ccx = r(c0x + f64::from(i) * grid.step)?;
            let ccy = r(c0y + f64::from(j) * grid.step)?;
            let v0 = [from[0] - ccx, from[1] - ccy];
            let v1 = [to[0] - ccx, to[1] - ccy];
            let r0 = (v0[0] * v0[0] + v0[1] * v0[1]).sqrt();
            let r1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
            if !(r0 > 0.0 && r1 > 0.0) || (r0 - r1).abs() > RADIUS_MISMATCH {
                continue;
            }
            let a0 = m::atan2(v0[1], v0[0]);
            let a1 = m::atan2(v1[1], v1[0]);
            let sweep = sweep_between(a0, a1, arc.ccw, false);
            // At most half a turn, and the turn the IR means (not the long way round).
            if sweep > m::PI || (sweep - phi).abs() > 0.25 {
                continue;
            }
            let mut dev: f64 = 0.0;
            for k in 0..=SAMPLES {
                let t = k as f64 / SAMPLES as f64;
                let a = a0 + s * sweep * t;
                let rr = r0 + (r1 - r0) * t;
                let (px, py) = (ccx + rr * m::cos(a), ccy + rr * m::sin(a));
                let d = ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt() - arc.radius;
                dev = dev.max(d.abs());
            }
            if dev <= tol && best.as_ref().is_none_or(|(b, _)| dev < *b) {
                best = Some((
                    dev,
                    Piece::Arc {
                        to,
                        ij: [ccx - from[0], ccy - from[1]],
                        ccw: arc.ccw,
                        radius: r0.max(r1),
                        center: [ccx, ccy],
                        start_angle: a0,
                        sweep,
                    },
                ));
            }
        }
    }
    Ok(best.map(|(_, p)| p))
}

/// The points of a written arc piece where X or Y is extreme (the axis-aligned directions it
/// passes), for the envelope check.
pub fn extremes(
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    sweep: f64,
    ccw: bool,
) -> Vec<[f64; 2]> {
    let s = if ccw { 1.0 } else { -1.0 };
    (0..4)
        .filter_map(|q| {
            // The directions at multiples of 90° the sweep passes (a piece sweeps at most 180°).
            let a = f64::from(q) * MAX_SWEEP;
            let d = (s * (a - start_angle)).rem_euclid(TAU);
            (d > 0.0 && d < sweep).then(|| {
                let (sn, cs) = m::sin_cos_deg(f64::from(q) * 90.0);
                [center[0] + radius * cs, center[1] + radius * sn]
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x: f64) -> f64 {
        x * x
    }

    fn grid3() -> Grid<'static> {
        Grid {
            round: &|v| crate::rounded(v, 3),
            step: 0.001,
        }
    }

    fn quarter(r: f64, c: [f64; 2]) -> PlaneArc {
        PlaneArc {
            center: c,
            radius: r,
            start_angle: -m::PI / 2.0,
            sweep: m::PI / 2.0,
            ccw: true,
            z0: -1.0,
            end: [c[0] + r, c[1], -1.0],
        }
    }

    /// The written path of a piece, sampled: its largest radial deviation from the IR circle.
    fn deviation(arc: &PlaneArc, from: [f64; 3], p: &Piece) -> f64 {
        let Piece::Arc { to, ij, ccw, .. } = *p else {
            return 0.0;
        };
        let c = [from[0] + ij[0], from[1] + ij[1]];
        let r0 = (sq(from[0] - c[0]) + sq(from[1] - c[1])).sqrt();
        let r1 = (sq(to[0] - c[0]) + sq(to[1] - c[1])).sqrt();
        let a0 = m::atan2(from[1] - c[1], from[0] - c[0]);
        let a1 = m::atan2(to[1] - c[1], to[0] - c[0]);
        let sw = sweep_between(a0, a1, ccw, false);
        let s = if ccw { 1.0 } else { -1.0 };
        (0..=1000)
            .map(|k| {
                let t = k as f64 / 1000.0;
                let a = a0 + s * sw * t;
                let rr = r0 + (r1 - r0) * t;
                let (x, y) = (c[0] + rr * m::cos(a), c[1] + rr * m::sin(a));
                ((sq(x - arc.center[0]) + sq(y - arc.center[1])).sqrt() - arc.radius).abs()
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn an_arc_on_the_grid_is_written_exactly() {
        let arc = quarter(5.0, [10.0, 10.0]);
        let p = pieces(&arc, [10.0, 5.0, -1.0], &grid3()).unwrap();
        assert_eq!(p.len(), 1);
        let Piece::Arc { to, ij, ccw, .. } = p[0] else {
            panic!("{p:?}")
        };
        assert_eq!((to, ij, ccw), ([15.0, 10.0, -1.0], [0.0, 5.0], true));
    }

    /// Off-grid arcs at many radii and positions: every written piece stays within half a grid
    /// diagonal plus FIT_EXTRA of the IR's circle (checked densely, independent of the fit's
    /// own samples), its radii agree within RADIUS_MISMATCH, and the pieces end at the
    /// rounded IR end.
    #[test]
    fn written_arcs_stay_within_the_rounding_band() {
        let tol = 0.001 * core::f64::consts::FRAC_1_SQRT_2 + FIT_EXTRA;
        let mut arcs_written = 0;
        let mut lines_written = 0;
        for i in 0..200 {
            let fi = i as f64;
            let r = 0.06 + 0.37 * fi + 0.0001234 * fi * fi;
            let c = [3.14259 + 0.01713 * fi, -2.71728 + 0.02931 * fi];
            let a = 0.1 + 0.731 * fi;
            let sweep = 0.2 + (fi * 0.377).rem_euclid(6.0);
            let ccw = i % 2 == 0;
            let s = if ccw { 1.0 } else { -1.0 };
            let ae = a + s * sweep;
            let arc = PlaneArc {
                center: c,
                radius: r,
                start_angle: a,
                sweep,
                ccw,
                z0: 0.0,
                end: [c[0] + r * m::cos(ae), c[1] + r * m::sin(ae), -0.5],
            };
            let g = grid3();
            let start = [
                (g.round)(c[0] + r * m::cos(a)).unwrap(),
                (g.round)(c[1] + r * m::sin(a)).unwrap(),
                0.0,
            ];
            let mut at = start;
            for p in pieces(&arc, start, &g).unwrap() {
                match p {
                    Piece::Arc { to, ij, .. } => {
                        let d = deviation(&arc, at, &p);
                        assert!(d <= tol + 1e-7, "arc {i}: deviation {d}");
                        let c2 = [at[0] + ij[0], at[1] + ij[1]];
                        let r0 = (sq(at[0] - c2[0]) + sq(at[1] - c2[1])).sqrt();
                        let r1 = (sq(to[0] - c2[0]) + sq(to[1] - c2[1])).sqrt();
                        assert!((r0 - r1).abs() <= RADIUS_MISMATCH + 1e-12, "arc {i}");
                        at = to;
                        arcs_written += 1;
                    }
                    Piece::Line { to } => {
                        let d = (sq(to[0] - c[0]) + sq(to[1] - c[1])).sqrt() - r;
                        assert!(d.abs() < 1e-9, "chord end off the circle");
                        at = [
                            (g.round)(to[0]).unwrap(),
                            (g.round)(to[1]).unwrap(),
                            (g.round)(to[2]).unwrap(),
                        ];
                        lines_written += 1;
                    }
                }
            }
            let end = arc.end.map(|v| (g.round)(v).unwrap());
            assert_eq!(at, end, "arc {i} ends elsewhere");
        }
        // Nearly every piece fits as an arc.
        assert!(
            arcs_written > 20 * lines_written,
            "{arcs_written} arcs, {lines_written} chords"
        );
    }

    #[test]
    fn a_full_turn_is_four_quarters() {
        let arc = PlaneArc {
            center: [0.0, 0.0],
            radius: 2.0,
            start_angle: 0.0,
            sweep: TAU,
            ccw: false,
            z0: 0.0,
            end: [2.0, 0.0, -1.0],
        };
        let p = pieces(&arc, [2.0, 0.0, 0.0], &grid3()).unwrap();
        let ends: Vec<[f64; 3]> = p
            .iter()
            .map(|p| match p {
                Piece::Arc { to, .. } => *to,
                Piece::Line { to } => *to,
            })
            .collect();
        assert_eq!(
            ends,
            [
                [0.0, -2.0, -0.25],
                [-2.0, 0.0, -0.5],
                [0.0, 2.0, -0.75],
                [2.0, 0.0, -1.0]
            ]
        );
        assert_eq!(sweep_between(0.0, 0.0, true, true), TAU);
        assert!((sweep_between(0.0, 1.0, false, false) - (TAU - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn extremes_are_the_axis_points_inside_the_sweep() {
        // From -90° counter-clockwise by 180°: passes 0° only (+X).
        let e = extremes([0.0, 0.0], 1.0, -m::PI / 2.0, m::PI, true);
        assert_eq!(e, [[1.0, 0.0]]);
        // Clockwise from 10° by 100°: passes 0° and -90°.
        let e = extremes(
            [0.0, 0.0],
            1.0,
            10f64.to_radians(),
            100f64.to_radians(),
            false,
        );
        assert_eq!(e.len(), 2);
    }
}
