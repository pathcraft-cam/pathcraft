//! Rotary finishing (`rotary_finish`, roadmap M7.14): the part turns on the setup's rotary axis
//! under a radial tool, and the tip rides on the radial cutter-location surface, passes running
//! around the axis or along it (architecture §12.1, "`Simultaneous`").
//!
//! Source: CL-based ("inverse tool offset") finishing as in B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications" (Kluwer, 1998), with the cutter
//! dropped along radial lines of the rotary axis by `pathcraft_mesh::DropCutter` (M7.9); the
//! passes are the "4-axis rotary" parallel passes of the same book's multi-axis chapter, laid
//! out in the cylindrical coordinates (x along the axis, the joint angle q, the radius ρ); the
//! chordal refinement between samples is `dropcutter`'s (its module note has the argument),
//! measured along each pose's own tool axis; the scallop between two passes is the elementary
//! geometry of two cutter profiles touching a circle (or a line), intersected on their bisector.
//!
//! **The radial tool.** A pose at (x, q, ρ) has its tip at `pivot + x·d + ρ·u(q)` and its tool
//! axis `u(q)`, where `d` is the joint's direction, the pivot is the joint's (the WCS origin,
//! D63) and `u(q)` is the tool axis forward kinematics gives at joint angle q
//! (`pathcraft_kin::fk`): the axis points from the rotary axis to the tip, perpendicular to it.
//! Every point carries q in degrees, unwrapped, as its joint hint. A tip within
//! `ir::ARC_RADIUS_TOL` of the rotary axis (or beyond it, the part not surrounding the axis
//! there) is an error (D143). The policy must be `radial` on a chain with exactly one part-side
//! rotary joint whose direction is perpendicular to the tool axis +Z (exactly: the radial axes
//! must be reachable), else `unsupported_axis_mode`.
//!
//! **Passes.** The tool centre covers the part's extent along the axis, `lo` to `hi` (its
//! vertices'), clipped away from the fixtures (below).
//!
//! * `around`: passes at most `stepover` apart along the axis, spread evenly from `lo` to `hi`,
//!   each a full turn of the joint, alternately forwards and back (so the joint stays within one
//!   turn), each joined to the next by a step along the axis on the surface.
//! * `along`: passes from `lo` to `hi` and back, alternately, at `n` joint angles a whole turn
//!   apart divided evenly, `n` the fewest that keeps them at most `stepover` apart on the
//!   cylinder of the stock's reach from the axis; each joined to the next by a turn on the
//!   surface.
//!
//! The joint's turn starts at 0, or for a limited joint at the angle nearest 0 from which the
//! passes fit its range; a range narrower than the passes need is `unsupported`.
//!
//! **Samples and moves.** The path in (x, q) is sampled at most `dropcutter::sample_spacing`
//! apart, measured as tip travel on the cylinder of the stock's reach (an angle step `s / r`):
//! so the tip moves no more between two samples, at any radius, than the raster's samples allow.
//! At each sample the cutter, grown by `allowance_xy` (`dropcutter::surface::grow`), drops along
//! `u(q)` onto the line through `pivot + x·d`; ρ is its tip's coordinate along `u(q)` plus
//! `allowance_z`. Each move is the IR's straight line: the tip on the chord, the tool axis
//! turning along the great circle, which for these poses is `u` at the angle interpolated with
//! the tip (the joint turning linearly, as the controller turns it). It is tested at its mid
//! and quarter points: there the cutter drops along that pose's own axis through that pose's
//! tip, and the tip must lie within `CHORD_TOL / 2` of where it lands (with the shank floor,
//! below). Otherwise the move is split at the mid-point of its (x, q) segment (a new sample),
//! down to `MIN_STEP` of tip travel and `MAX_DEPTH` halvings. A move that short still below the
//! surface by more than `CHORD_TOL` (the cutter's rim reaching a wall) ends the chain there,
//! and the next chain starts at its end: no move between them is emitted, linking joins them
//! (M7.12). A move whose test poses lie above the surface by more is kept (it cuts nothing
//! there).
//!
//! **Off the part.** Where the cutter has no part within its radius along a drop line (a hole
//! through the part, a gap between two parts), the chain ends at the last sample with contact
//! (bisected to `MIN_STEP`) and starts again at the next; the stretches it leaves are the
//! warning `off_part` (the count, the total length of tip travel and the first place).
//!
//! **Shank and holder.** No in-process material is read for a turned tool axis, so the material
//! before the operation is taken as the whole stock: the cylinder of the stock's reach `r_s`
//! about the axis, which holds the stock and the part (a part reaching further than the stock,
//! by more than `ARC_RADIUS_TOL`, is an error at the setup's stock). The shank and holder pieces
//! (`dropcutter::body::pieces`) stay outside it: the tip stays at least
//! `r_s − lowest + BODY_CLEARANCE` from the axis, `lowest` being the lowest piece's height above
//! the tip (the flute length). Then every piece lies beyond everything the stock and the part
//! hold, at any angle. Where that holds the tip more than `CHORD_TOL` above the cutter's own
//! location the flutes leave the surface uncut: the warning `shank_lift` (the count, the most
//! and the first place).
//!
//! **Fixtures.** The setup's fixtures turn with the part (workpiece frame). The tool centre
//! keeps away from each fixture's extent along the axis by the tool's widest radius (cutter,
//! shank or holder): a fixture at one end of the part shortens the passes there (the warning
//! `unreachable` names the stretch), a fixture between the part's ends is `unsupported`.
//!
//! **Entries and exits.** Each chain starts at its first point on the surface, its
//! `material_above` `r_s − ρ` (the stock's reach above it along its tool axis; less than 0 for a
//! first point beyond `r_s`): linking enters it along the tool axis, a rapid to its standoff
//! above the material and the plunge at the plunge feed, and refuses a tool that cannot plunge
//! that deep. It ends with a radial move from its last point out to `r_s`: the cutter's own
//! profile leaves material around it above its tip, which a rapid retract would sweep through.
//! Chains have no waste side and no lead room (no lead on the radial surface), no bends (every
//! move straight), no feed factors and one group each; linking keeps their order (`reorder`
//! off).
//!
//! **Scallop** ([`scallop`]). `around` passes leave the cusp of a straight cut between two
//! parallel passes `s` apart, as a raster's on a flat floor (a ball R: `R − √(R² − (s/2)²)`; a
//! bull-nose: its corner's where the flats do not overlap; a flat end mill: none). `along`
//! passes, an angle `Δq` apart, leave the cusp between two cutters touching a cylinder of the
//! tip's radius ρ at angles `Δq` apart, where their profiles cross on the bisector; it grows with
//! ρ, so the plan declares it at the stock's reach plus `allowance_z`. Passes whose profiles do
//! not cross there (a stepover too wide for that cylinder) are an error at the stepover. As for
//! the 3-axis finishes, the declaration is the cusp on that design surface: a sharper convex
//! curvature across the passes (a lobe's nose) or a face inclined to them leaves more, which the
//! verifier's coverage shows.
//!
//! **Places.** A diagnostic's `at` is in the workpiece frame, as the poses are: a pipeline that
//! maps an operation frame's places back (`operation_motion(..).inverse()`) leaves these alone.
//!
//! **Heights.** `allowance_xy` and `allowance_z` as for `dropcutter` (from 0 to
//! `dropcutter::MAX_ALLOWANCE`); `top`, `bottom` and `step_down` do not apply and are errors.
//! Selections other than the whole part are `unsupported`.

use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::context::Context;
use crate::dropcutter;
use crate::dropcutter::surface;
use crate::pose::PoseChain;
use crate::pose::PosePoint;
use crate::pose::PoseToolpath;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::ARC_RADIUS_TOL;
use pathcraft_ir::JointHint;
use pathcraft_job::RotaryPasses;
use pathcraft_job::Selection;
use pathcraft_job::SimultaneousPolicy;
use pathcraft_job::ToolAxis;
use pathcraft_kin::Chain as KinChain;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;

#[cfg(test)]
pub(crate) mod tests;

/// Diagnostic: a fixture keeps the tool from part of the part's length (a warning).
pub const UNREACHABLE: &str = code::UNREACHABLE;

/// The parameters of a rotary finishing operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotaryFinish {
    /// Distance between passes (mm): along the axis for `around`, on the cylinder of the stock's
    /// reach for `along`; above 0 and at most the effective diameter.
    pub stepover: f64,
    pub passes: RotaryPasses,
}

impl RotaryFinish {
    /// The parameters of a job's `rotary_finish` operation.
    pub fn of(r: &pathcraft_job::RotaryFinish) -> RotaryFinish {
        RotaryFinish {
            stepover: r.stepover,
            passes: r.passes,
        }
    }
}

/// What rotary finishing returns: pose chains, warnings, and the scallop it declares (mm,
/// [`scallop`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PosePlan {
    pub toolpath: PoseToolpath,
    pub diagnostics: Vec<Diagnostic>,
    pub scallop: f64,
}

/// The rotary joint and its radial tool axes.
#[derive(Debug, Clone)]
pub(crate) struct Turn {
    pivot: Vec3,
    dir: Vec3,
    /// The tool axis at joint angle 0 and at a quarter turn (`kin::fk`).
    u0: Vec3,
    u90: Vec3,
    name: String,
}

impl Turn {
    /// The radial tool axis at joint angle `q` (radians).
    fn axis(&self, q: f64) -> Vec3 {
        self.u0 * m::cos(q) + self.u90 * m::sin(q)
    }

    fn unit(&self, q: f64) -> Option<UnitVec3> {
        UnitVec3::new(self.axis(q))
    }

    /// The point of the rotary axis at `x` along it.
    fn on_axis(&self, x: f64) -> Vec3 {
        self.pivot + self.dir * x
    }

    /// The coordinate of `p` along the rotary axis.
    fn along(&self, p: Vec3) -> f64 {
        (p - self.pivot).dot(self.dir)
    }

    /// The distance of `p` from the rotary axis.
    fn reach(&self, p: Vec3) -> f64 {
        let v = p - self.pivot;
        (v - self.dir * v.dot(self.dir)).length()
    }

    fn tip(&self, at: Param, rho: f64) -> Vec3 {
        self.on_axis(at.x) + self.axis(at.q) * rho
    }
}

/// A place on the pass path: `x` along the axis (mm), `q` the joint angle (radians, unwrapped).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Param {
    pub x: f64,
    pub q: f64,
}

impl Param {
    fn lerp(self, o: Param, t: f64) -> Param {
        Param {
            x: self.x + (o.x - self.x) * t,
            q: self.q + (o.q - self.q) * t,
        }
    }
}

/// A sample: its place and, where the cutter has part within its radius, the tip's radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    pub at: Param,
    pub rho: Option<f64>,
}

/// Where the tracing stopped.
pub(crate) enum Stop {
    Drop(DropError),
    Budget,
    /// A tip within `ARC_RADIUS_TOL` of the axis, or beyond it, at this place.
    OnAxis(Param, f64),
    /// No unit tool axis at this joint angle (radians).
    NoAxis(f64),
    /// The command's cancellation token (or another error of `checkpoint`).
    Cancelled(StrategyError),
}

impl From<DropError> for Stop {
    fn from(e: DropError) -> Self {
        Stop::Drop(e)
    }
}

/// The lift the shank floor gives: count, most, first place.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lift {
    count: usize,
    most: f64,
    first: Param,
}

/// The tracer: samples the pass path, refines the moves and collects the runs.
struct Tracer<'a> {
    bvh: &'a Bvh,
    ctx: &'a Context,
    turn: &'a Turn,
    grown: Cutter,
    a_z: f64,
    /// The lowest tip radius the shank and holder allow.
    floor: f64,
    /// Roughing's level: the lowest tip radius, and the tip's radius where the cutter has no
    /// part within its radius.
    level: Option<f64>,
    /// The cylinder the samples are spaced on (the stock's reach).
    r_space: f64,
    drops: usize,
    /// The most drops the plan may make (`MAX_DROPS`; less in tests).
    budget: usize,
    runs: Vec<Vec<Sample>>,
    open: Option<Vec<Sample>>,
    /// Where the open gap started, when the last run ended off the part.
    gap_from: Option<Param>,
    gaps: Vec<(Param, Param)>,
    lift: Option<Lift>,
}

impl<'a> Tracer<'a> {
    /// The tip radius the tool needs at `at`, with the drop counted against the budget.
    fn sample(&mut self, at: Param) -> Result<Sample, Stop> {
        let rho = self.required(self.turn.on_axis(at.x), at.q, Some(at))?;
        if let Some(r) = rho
            && r <= ARC_RADIUS_TOL
        {
            return Err(Stop::OnAxis(at, r));
        }
        Ok(Sample { at, rho })
    }

    /// The lowest coordinate along the axis `u(q)` that the tip may take on the line through
    /// `through` along it, the shank floor included; `None` without part within the cutter's
    /// radius (the cutter is clear of the part anywhere on the line). A lift by the floor is
    /// counted at a sample (`at`), not at a move's test points.
    fn required(&mut self, through: Vec3, q: f64, at: Option<Param>) -> Result<Option<f64>, Stop> {
        self.drops = self.drops.saturating_add(1);
        if self.drops > self.budget {
            return Err(Stop::Budget);
        }
        // Every drop: one long segment may take many.
        self.ctx.checkpoint().map_err(Stop::Cancelled)?;
        let w = self.turn.unit(q).ok_or(Stop::NoAxis(q))?;
        let dc = DropCutter::new(self.bvh, &self.grown, w)?;
        let Some(c) = dc.drop_at(through)? else {
            return Ok(self.level.map(|l| l.max(self.floor)));
        };
        let cl = (c.tip - self.turn.pivot).dot(w.get()) + self.a_z;
        let cl_level = self.level.map_or(cl, |l| cl.max(l));
        if let Some(at) = at
            && self.floor > cl_level + surface::CHORD_TOL
        {
            let lift = self.floor - cl_level;
            self.lift = Some(match self.lift {
                None => Lift {
                    count: 1,
                    most: lift,
                    first: at,
                },
                Some(l) => Lift {
                    count: l.count.saturating_add(1),
                    most: l.most.max(lift),
                    first: l.first,
                },
            });
        }
        Ok(Some(cl_level.max(self.floor)))
    }

    /// The tip travel (mm) between two places, on the sampling cylinder.
    fn length(&self, a: Param, b: Param) -> f64 {
        let dx = b.x - a.x;
        let dq = (b.q - a.q) * self.r_space;
        (dx * dx + dq * dq).sqrt()
    }

    fn push(&mut self, s: Sample) {
        match &mut self.open {
            Some(run) => run.push(s),
            None => {
                if let Some(from) = self.gap_from.take() {
                    self.gaps.push((from, s.at));
                }
                self.open = Some(vec![s]);
            }
        }
    }

    fn close(&mut self, off_part: bool) {
        if let Some(run) = self.open.take() {
            if off_part {
                self.gap_from = run.last().map(|s| s.at);
            }
            self.runs.push(run);
        }
    }

    /// Takes the path on from sample `a` (already pushed, or a gap) to sample `b`.
    fn join(&mut self, a: Sample, b: Sample, depth: usize) -> Result<(), Stop> {
        let short = self.length(a.at, b.at) <= surface::MIN_STEP || depth >= surface::MAX_DEPTH;
        match (a.rho, b.rho) {
            (None, None) => Ok(()),
            (Some(ra), Some(rb)) => {
                let (lo, hi) = self.deviation(a.at, ra, b.at, rb)?;
                let e = surface::CHORD_TOL;
                if lo >= -e / 2.0 && hi <= e / 2.0 {
                    self.push(b);
                    return Ok(());
                }
                if short {
                    if lo < -e {
                        // Still into the part: end the chain here, start the next at `b`.
                        self.close(false);
                    }
                    self.push(b);
                    return Ok(());
                }
                let mid = self.sample(a.at.lerp(b.at, 0.5))?;
                self.join(a, mid, depth + 1)?;
                self.join(mid, b, depth + 1)
            }
            _ if short => {
                if b.rho.is_some() {
                    self.push(b);
                } else {
                    self.close(true);
                }
                Ok(())
            }
            _ => {
                let mid = self.sample(a.at.lerp(b.at, 0.5))?;
                self.join(a, mid, depth + 1)?;
                self.join(mid, b, depth + 1)
            }
        }
    }

    /// The lowest and highest height of the move from `a` to `b` above the surface at its
    /// quarter, mid and three-quarter points, each along that pose's own tool axis. A point
    /// without part within the cutter's radius is clear of it but not on the surface: the
    /// highest is then infinite, so that the move is refined.
    fn deviation(&mut self, a: Param, ra: f64, b: Param, rb: f64) -> Result<(f64, f64), Stop> {
        let (ta, tb) = (self.turn.tip(a, ra), self.turn.tip(b, rb));
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut clear = false;
        for t in [0.25, 0.5, 0.75] {
            let at = a.lerp(b, t);
            let tip = ta + (tb - ta) * t;
            let Some(req) = self.required(tip, at.q, None)? else {
                clear = true;
                continue;
            };
            let h = (tip - self.turn.pivot).dot(self.turn.axis(at.q)) - req;
            lo = lo.min(h);
            hi = hi.max(h);
        }
        if clear {
            return Ok((lo.min(0.0), f64::INFINITY));
        }
        Ok((lo, hi))
    }

    /// Samples the segment from `from` to `to` of the pass path and refines the moves; `last` is
    /// the sample the path is at (the segment's start, already taken), `None` at the start.
    fn segment(
        &mut self,
        last: Option<Sample>,
        from: Param,
        to: Param,
        spacing: f64,
    ) -> Result<Sample, Stop> {
        let len = self.length(from, to);
        // At most `MAX_DROPS` intervals: more would exceed the budget anyway.
        let n = steps(len, spacing).ok_or(Stop::Budget)?;
        let mut prev = match last {
            Some(s) => s,
            None => {
                let s = self.sample(from)?;
                if s.rho.is_some() {
                    self.push(s);
                } else {
                    // The path starts off the part: a gap from here to the first contact.
                    self.gap_from = Some(from);
                }
                s
            }
        };
        for k in 1..=n {
            let at = if k == n {
                to
            } else {
                from.lerp(to, k as f64 / n as f64)
            };
            let s = self.sample(at)?;
            self.join(prev, s, 0)?;
            prev = s;
        }
        Ok(prev)
    }
}

/// The number of equal intervals at most `spacing` long that cover `len`, at least 1; `None`
/// beyond `MAX_DROPS`.
fn steps(len: f64, spacing: f64) -> Option<usize> {
    let n = (len / spacing).ceil();
    if !(n.is_finite() && n <= dropcutter::MAX_DROPS as f64) {
        return None;
    }
    Some((n as usize).max(1))
}

fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

fn deg(q: f64) -> f64 {
    q * 180.0 / m::PI
}

/// The scallop between neighbouring passes of `cutter` (mm), as the module note gives it:
/// for `around` passes `spacing` mm apart along the axis; for `along` passes `spacing` radians
/// apart about it, on the cylinder of the tip's radius `rho`. `None` when two `along` passes'
/// profiles do not cross there (strips between them are never touched), and for a cone kind.
pub fn scallop(cutter: Cutter, passes: RotaryPasses, spacing: f64, rho: f64) -> Option<f64> {
    let big_r = cutter.diameter() / 2.0;
    let r = match cutter {
        Cutter::Flat { .. } => 0.0,
        Cutter::Ball { .. } => big_r,
        Cutter::Bull { r, .. } => r,
        // A drill is taken by no operation but `drill` (D151), and refused before any plan
        // (`OpKind::takes_cutter`).
        Cutter::Vbit { .. }
        | Cutter::Chamfer { .. }
        | Cutter::Engraver { .. }
        | Cutter::ThreadMill { .. }
        | Cutter::Drill { .. } => return None,
    };
    let flat = big_r - r;
    match passes {
        RotaryPasses::Around => {
            // The flats of neighbouring passes overlap up to 2 (R − r); beyond, the corners
            // meet as two circles of radius r.
            let half = (spacing - 2.0 * flat) / 2.0;
            Some(if half <= 0.0 {
                0.0
            } else if half >= r {
                r
            } else {
                r - (r * r - half * half).sqrt()
            })
        }
        RotaryPasses::Along => {
            let h = spacing / 2.0;
            let (c, s) = (m::cos(h), m::sin(h));
            if !(c > 0.0 && rho > 0.0) {
                return None;
            }
            // On the bisector at distance t from the axis: the flat bottom's line first.
            let t = rho / c;
            if t * s <= flat {
                return Some(t - rho);
            }
            if r <= 0.0 {
                return None;
            }
            // Then the corner circle: centre (ρ + r) along the pass's axis and R − r across.
            let along = rho + r;
            let bc = along * c + flat * s;
            let disc = bc * bc - (along * along + flat * flat - r * r);
            if disc < 0.0 {
                return None;
            }
            let t = bc - disc.sqrt();
            (t * s <= big_r).then_some((t - rho).max(0.0))
        }
    }
}

/// The `along` passes round a stock that reaches `r_s` from the axis: how many, and the angle
/// between neighbours (radians), a whole turn divided evenly so that they are at most
/// `stepover` apart on the stock's surface. `None` beyond `MAX_DROPS`.
fn along_passes(r_s: f64, stepover: f64) -> Option<(usize, f64)> {
    let turn = 2.0 * m::PI;
    let n = steps(turn * r_s, stepover)?;
    Some((n, turn / n as f64))
}

/// The scallop rotary finishing `p` declares before any plan exists (mm), for a stock that
/// reaches `r_s` from the axis and an `allowance_z` of `a_z`: [`scallop`] at the spacing the
/// plan gives its passes and at the tip's radius `r_s + a_z`. `along` passes are spaced by the
/// stock alone ([`along_passes`]), so this is the plan's own value; `around` passes divide the
/// part's length evenly into steps of at most `stepover`, so this is the cusp at the stepover,
/// the plan's where the length is a whole number of stepovers and never below it. How far
/// above: `n` steps cover a length of more than `n − 1` stepovers, so the plan's spacing is
/// more than `(n − 1)/n` of the stepover, and a cusp that grows with the square of the spacing
/// (a ball's or a corner's, small against its radius) is declared at most about `2/n` of
/// itself too large. `None` where [`scallop`] is, and for values no plan takes.
pub fn declared_scallop(cutter: Cutter, p: &RotaryFinish, r_s: f64, a_z: f64) -> Option<f64> {
    if !(p.stepover.is_finite() && p.stepover > 0.0 && r_s.is_finite() && r_s > 0.0) {
        return None;
    }
    let spacing = match p.passes {
        RotaryPasses::Around => p.stepover,
        RotaryPasses::Along => along_passes(r_s, p.stepover)?.1,
    };
    scallop(cutter, p.passes, spacing, r_s + a_z)
}

/// What a radial operation is, for its messages and pointers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kind {
    /// The operation's name in messages ("rotary finishing").
    pub what: &'static str,
    /// The pointer of its kind's fields below the operation ("/kind/rotary_finish").
    pub at: &'static str,
    /// Whether it takes `heights.step_down` (roughing's radial levels).
    pub levels: bool,
}

/// An operation's radial set-up: the joint, the tool, the part along the axis, the stock's
/// reach, and the warnings so far; what rotary finishing and roughing share.
pub(crate) struct Radial<'a> {
    ctx: &'a Context,
    kind: Kind,
    turn: Turn,
    range: Range,
    /// The real cutter and the cutter grown by `allowance_xy`.
    pub cutter: Cutter,
    grown: Cutter,
    pub a_z: f64,
    /// The lowest tip radius the shank and holder allow.
    floor: f64,
    /// The stock's reach from the axis.
    pub r_s: f64,
    /// The tool centre's extent along the axis.
    lo: f64,
    hi: f64,
    bvh: Bvh,
    /// The part's triangle count, which bounds the crossings of a line.
    triangles: usize,
    /// The drop-cutter queries made so far by every trace of the plan, held to `MAX_DROPS`
    /// together.
    drops: std::cell::Cell<usize>,
    budget: usize,
    pub diagnostics: Vec<Diagnostic>,
}

/// A pass path: places in (x, q), joined by straight segments, with the joint's turn it needs
/// and the spacing of its passes (mm along the axis, or radians about it).
pub(crate) struct PassPath {
    path: Vec<Param>,
    pub between: f64,
}

/// The runs a trace leaves, with its gaps and lifts.
pub(crate) struct Traced {
    pub runs: Vec<Vec<Sample>>,
    pub gaps: Vec<(Param, Param)>,
    lift: Option<Lift>,
}

impl<'a> Radial<'a> {
    pub(crate) fn fail(&self, code: &'static str, field: &str, msg: String) -> StrategyError {
        StrategyError::new(code, format!("{}{field}", self.ctx.op_pointer), msg)
    }

    /// Checks the operation and resolves its set-up (the module note has the rules).
    pub(crate) fn prepare(
        ctx: &'a Context,
        kind: Kind,
        kin: &KinChain,
        part: &Mesh,
        stock_r: f64,
    ) -> Result<Radial<'a>, StrategyError> {
        let op = ctx.op_pointer.as_str();
        let what = kind.what;
        let fail =
            |code, field: &str, msg: String| StrategyError::new(code, format!("{op}{field}"), msg);

        // The policy and the joint.
        match &ctx.tool_axis {
            ToolAxis::Simultaneous { policy }
                if SimultaneousPolicy::parse(policy) == Some(SimultaneousPolicy::Radial) => {}
            _ => {
                return Err(fail(
                    code::UNSUPPORTED_AXIS_MODE,
                    "/tool_axis",
                    format!(
                        "{what} turns the part under a radial tool: it takes \
                         `{{\"simultaneous\": {{\"policy\": \"radial\"}}}}`"
                    ),
                ));
            }
        }
        let axis_mode =
            |msg: String| fail(code::UNSUPPORTED_AXIS_MODE, "/tool_axis/simultaneous", msg);
        let ri = kin.single_part_rotary().ok_or_else(|| {
            axis_mode(
                "a radial tool needs a machine with exactly one rotary joint, on the part side"
                    .to_owned(),
            )
        })?;
        let joint = kin
            .joints()
            .get(ri)
            .ok_or_else(|| axis_mode("the machine's rotary joint is missing".to_owned()))?;
        let JointKind::Rotary { pivot, range } = joint.kind else {
            return Err(axis_mode(
                "the machine's rotary joint is not rotary".to_owned(),
            ));
        };
        let d = joint.dir.get();
        let axis_at = |q: f64| -> Result<Vec3, StrategyError> {
            let mut v = vec![0.0; kin.joints().len()];
            if let Some(slot) = v.get_mut(ri) {
                *slot = q;
            }
            pathcraft_kin::fk(kin, &pathcraft_kin::Joints(v))
                .map(|pose| pose.axis.get())
                .map_err(|e| axis_mode(format!("the tool axis of joint {}: {e:?}", joint.name)))
        };
        // The spindle's axis is the tool axis the chain gives at angle 0 (`kin::fk`), not a
        // literal +Z.
        let u0 = axis_at(0.0)?;
        if d.dot(u0) != 0.0 {
            return Err(axis_mode(format!(
                "joint {} turns about {d}, which is not perpendicular to the spindle's axis {u0}: \
                 no tool axis through and perpendicular to it is reachable",
                joint.name
            )));
        }
        let turn = Turn {
            pivot,
            dir: d,
            u0,
            u90: axis_at(m::PI / 2.0)?,
            name: joint.name.clone(),
        };

        // The tool and the heights.
        let tool = &ctx.tool;
        let cutter = tool.effective_cutter();
        // The end mills only: every other kind by name, so a new one is refused until it is
        // planned for (a drill's point is no end mill's, #200).
        let end_mill = match cutter {
            Cutter::Flat { .. } | Cutter::Ball { .. } | Cutter::Bull { .. } => true,
            Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => false,
        };
        if !end_mill {
            return Err(fail(
                code::UNSUPPORTED,
                "/tool",
                format!(
                    "{what} takes flat, ball and bull-nose end mills; tool T{} ({}) is a {}",
                    tool.number,
                    tool.name,
                    cutter.kind_name()
                ),
            ));
        }
        let h = ctx.heights;
        let mut refused = vec![(h.top, "top"), (h.bottom, "bottom")];
        if !kind.levels {
            refused.push((h.step_down, "step_down"));
        }
        for (v, field) in refused {
            if v.is_some() {
                return Err(fail(
                    code::INVALID_VALUE,
                    &format!("/heights/{field}"),
                    format!(
                        "{what} works from the stock's reach about the rotary axis to the part; \
                         `{field}` does not apply to it"
                    ),
                ));
            }
        }
        let allowance = |v: Option<f64>, field: &str| -> Result<f64, StrategyError> {
            let a = v.unwrap_or(0.0);
            if a.is_finite() && (0.0..=dropcutter::MAX_ALLOWANCE).contains(&a) {
                Ok(a)
            } else {
                Err(fail(
                    code::INVALID_VALUE,
                    &format!("/heights/{field}"),
                    format!(
                        "{a} is not a finite allowance from 0 to {} mm",
                        dropcutter::MAX_ALLOWANCE
                    ),
                ))
            }
        };
        let a_xy = allowance(h.allowance_xy, "allowance_xy")?;
        let a_z = allowance(h.allowance_z, "allowance_z")?;
        if !matches!(ctx.select, Selection::All) {
            return Err(fail(
                code::UNSUPPORTED,
                "/geometry/select",
                format!("{what} works on the whole part; it takes no selection yet"),
            ));
        }
        if !(stock_r.is_finite() && stock_r > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/stock", ctx.setup_pointer),
                format!("the stock's reach from the rotary axis, {stock_r} mm, is not above 0"),
            ));
        }

        // The part along the axis.
        let geo_at = format!("{op}/geometry/part");
        let (mut lo, mut hi, mut reach) = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
        for &v in part.vertices() {
            let x = turn.along(v);
            lo = lo.min(x);
            hi = hi.max(x);
            reach = reach.max(turn.reach(v));
        }
        if !(lo.is_finite() && hi.is_finite() && reach.is_finite()) {
            return Err(StrategyError::new(
                code::NOTHING_TO_CUT,
                geo_at,
                "the part has no vertices".to_owned(),
            ));
        }
        // The part lies inside the stock: a part beyond it would hold more material than the
        // stock's cylinder, which the entries, exits and the shank's floor are measured from.
        // Within `ARC_RADIUS_TOL` (a part as wide as its round stock) the part's reach counts.
        if reach > stock_r + ARC_RADIUS_TOL {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/stock", ctx.setup_pointer),
                format!(
                    "the part reaches {} mm from the rotary axis, beyond the stock's {} mm: the \
                     stock must hold the part",
                    num(reach),
                    num(stock_r)
                ),
            ));
        }
        let r_s = stock_r.max(reach);
        let bvh =
            Bvh::new(part).map_err(|e| StrategyError::new(e.code(), geo_at, e.to_string()))?;
        let grown = surface::grow(cutter, a_xy).ok_or_else(|| {
            fail(
                code::UNSUPPORTED,
                "/tool",
                format!("the drop-cutter does not model a {}", cutter.kind_name()),
            )
        })?;
        let pieces = dropcutter::body::pieces(tool)
            .map_err(|msg| fail(code::TOO_LARGE, "/tool/holder", msg))?;
        let lowest = pieces
            .iter()
            .map(|p| p.offset)
            .fold(f64::INFINITY, f64::min);
        let widest = pieces
            .iter()
            .map(|p| p.cutter.diameter() / 2.0)
            .fold(grown.diameter() / 2.0, f64::max);
        let floor = if lowest.is_finite() {
            r_s - lowest + surface::BODY_CLEARANCE
        } else {
            f64::NEG_INFINITY
        };

        // Fixtures keep the tool away along the axis.
        let mut diagnostics = Vec::new();
        for (i, f) in ctx.fixtures.iter().enumerate() {
            let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
            for k in 0..8 {
                let c = Vec3::new(
                    if k & 1 == 0 { f.min.x } else { f.max.x },
                    if k & 2 == 0 { f.min.y } else { f.max.y },
                    if k & 4 == 0 { f.min.z } else { f.max.z },
                );
                let x = turn.along(c);
                a = a.min(x);
                b = b.max(x);
            }
            let (a, b) = (a - widest, b + widest);
            if b < lo || a > hi {
                continue;
            }
            let (was_lo, was_hi) = (lo, hi);
            if a <= lo {
                lo = b;
            } else if b >= hi {
                hi = a;
            } else {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{}/fixtures/{i}", ctx.setup_pointer),
                    format!(
                        "the fixture lies between the part's ends along the rotary axis (within \
                         the tool's reach from {} to {} mm), so the passes cannot run past it",
                        num(a),
                        num(b)
                    ),
                ));
            }
            if lo > hi {
                return Err(StrategyError::new(
                    code::NOTHING_TO_CUT,
                    format!("{}/fixtures/{i}", ctx.setup_pointer),
                    format!(
                        "the fixture reaches over the whole part along the rotary axis (from {} \
                         to {} mm, the tool's widest radius {} mm included): nothing is left to \
                         cut",
                        num(a),
                        num(b),
                        num(widest)
                    ),
                ));
            }
            let (from, to) = if lo > was_lo {
                (was_lo, lo)
            } else {
                (hi, was_hi)
            };
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: UNREACHABLE,
                pointer: format!("{}/fixtures/{i}", ctx.setup_pointer),
                message: format!(
                    "the fixture keeps the tool (its widest radius {} mm) from the part between \
                     {} and {} mm along the rotary axis: that stretch is not cut",
                    num(widest),
                    num(from),
                    num(to)
                ),
                // A stretch along the axis, not one place: the pointer names the fixture.
                at: None,
            });
        }
        Ok(Radial {
            ctx,
            kind,
            turn,
            range,
            cutter,
            grown,
            a_z,
            floor,
            r_s,
            lo,
            hi,
            bvh,
            triangles: part.triangles().len(),
            drops: std::cell::Cell::new(0),
            budget: dropcutter::MAX_DROPS,
            diagnostics,
        })
    }

    /// The pass path for `passes` at most `stepover` mm apart (along the axis, or on the
    /// cylinder of the stock's reach), its angles within the joint's range.
    pub(crate) fn passes(
        &self,
        passes: RotaryPasses,
        stepover: f64,
    ) -> Result<PassPath, StrategyError> {
        let kind_at = self.kind.at;
        let (lo, hi) = (self.lo, self.hi);
        let too_many = || {
            self.fail(
                code::TOO_LARGE,
                &format!("{kind_at}/stepover"),
                "the passes are too many".to_owned(),
            )
        };
        let turn_full = 2.0 * m::PI;
        let (path, span, between) = match passes {
            RotaryPasses::Around => {
                let n = steps(hi - lo, stepover).ok_or_else(too_many)?;
                let n = if hi > lo { n } else { 0 };
                let between = if n > 0 { (hi - lo) / n as f64 } else { 0.0 };
                let mut path = Vec::new();
                for i in 0..=n {
                    let x = if i == n { hi } else { lo + between * i as f64 };
                    let (q0, q1) = if i % 2 == 0 {
                        (0.0, turn_full)
                    } else {
                        (turn_full, 0.0)
                    };
                    path.push(Param { x, q: q0 });
                    path.push(Param { x, q: q1 });
                }
                (path, turn_full, between)
            }
            RotaryPasses::Along => {
                let (n, between) = along_passes(self.r_s, stepover).ok_or_else(too_many)?;
                let mut path = Vec::new();
                for j in 0..n {
                    let q = between * j as f64;
                    let (x0, x1) = if j % 2 == 0 { (lo, hi) } else { (hi, lo) };
                    path.push(Param { x: x0, q });
                    path.push(Param { x: x1, q });
                }
                (path, between * n.saturating_sub(1) as f64, between)
            }
        };
        let q0 = match self.range {
            Range::Continuous => 0.0,
            Range::Limited { min, max } => {
                if max - min < span {
                    return Err(self.fail(
                        code::UNSUPPORTED,
                        &format!("{kind_at}/passes"),
                        format!(
                            "the passes turn joint {} by {}°, and its range is {}° to {}°",
                            self.turn.name,
                            num(deg(span)),
                            num(deg(min)),
                            num(deg(max))
                        ),
                    ));
                }
                // Not `f64::clamp`: `max - span` may round one ulp below `min` after the check
                // above, and `clamp` panics on that (rule 3); kin's limits allow the ulp.
                0.0_f64.max(min).min(max - span)
            }
        };
        Ok(PassPath {
            path: path
                .into_iter()
                .map(|a| Param {
                    x: a.x,
                    q: a.q + q0,
                })
                .collect(),
            between,
        })
    }

    /// The error for a stop of the tracing; a budget overrun is `too_large` at `budget` (the
    /// field below the operation that makes the plan this large).
    fn stop(&self, s: Stop, budget: &str) -> StrategyError {
        match s {
            Stop::Drop(e) => StrategyError::new(
                e.code(),
                format!("{}/tool", self.ctx.op_pointer),
                e.to_string(),
            ),
            Stop::Budget => self.fail(
                code::TOO_LARGE,
                budget,
                format!(
                    "the plan needs more than {} cutter locations in all; use a larger {}",
                    self.budget,
                    budget.rsplit('/').next().unwrap_or("stepover")
                ),
            ),
            Stop::Cancelled(e) => e,
            Stop::NoAxis(q) => self.fail(
                code::INVALID_VALUE,
                "/tool_axis/simultaneous",
                format!("the machine's chain gives no tool axis at {}°", num(deg(q))),
            ),
            Stop::OnAxis(at, rho) => self.fail(
                code::INVALID_VALUE,
                "/geometry/part",
                format!(
                    "at {} mm along the rotary axis and {}° of joint {} the tool's tip would \
                     stand {} mm from the axis: a radial tool needs part around the axis, its tip \
                     more than {} mm from it (D143)",
                    num(at.x),
                    num(deg(at.q)),
                    self.turn.name,
                    num(rho),
                    ARC_RADIUS_TOL
                ),
            ),
        }
    }

    /// Traces `path` on the radial cutter-location surface; with `level`, the tip stays at
    /// least that far from the axis and stands there where the cutter has no part within its
    /// radius (roughing's level), else such stretches are gaps.
    /// Every trace of a plan shares one budget of `MAX_DROPS` drop-cutter queries; an overrun
    /// is `too_large` at `budget` (a field below the operation, such as
    /// `/kind/rotary_finish/stepover`).
    pub(crate) fn trace(
        &self,
        path: &PassPath,
        level: Option<f64>,
        budget: &str,
    ) -> Result<Traced, StrategyError> {
        let spacing = dropcutter::sample_spacing(self.grown, self.grown.diameter() / 2.0);
        let mut tracer = Tracer {
            bvh: &self.bvh,
            ctx: self.ctx,
            turn: &self.turn,
            grown: self.grown,
            a_z: self.a_z,
            floor: self.floor,
            level,
            r_space: self.r_s,
            drops: self.drops.get(),
            budget: self.budget,
            runs: Vec::new(),
            open: None,
            gap_from: None,
            gaps: Vec::new(),
            lift: None,
        };
        let mut last = None;
        for pair in path.path.windows(2) {
            let [a, b] = pair else { continue };
            let step = tracer.segment(last, *a, *b, spacing);
            self.drops.set(tracer.drops);
            last = Some(step.map_err(|s| self.stop(s, budget))?);
        }
        tracer.close(false);
        // A path that ends off the part: its last gap runs to the path's end.
        if let (Some(from), Some(&end)) = (tracer.gap_from.take(), path.path.last()) {
            tracer.gaps.push((from, end));
        }
        Ok(Traced {
            runs: tracer.runs,
            gaps: tracer.gaps,
            lift: tracer.lift,
        })
    }

    /// Adds the warnings of a trace: its gaps (`off_part`) and its lifts (`shank_lift`).
    pub(crate) fn report(&mut self, t: &Traced) {
        self.report_gaps(t);
        self.report_lift(t);
    }

    fn report_gaps(&mut self, t: &Traced) {
        let op = &self.ctx.op_pointer;
        let name = &self.turn.name;
        if !t.gaps.is_empty() {
            let total: f64 = t
                .gaps
                .iter()
                .map(|(a, b)| {
                    let (dx, dq) = (b.x - a.x, (b.q - a.q) * self.r_s);
                    (dx * dx + dq * dq).sqrt()
                })
                .sum();
            let (a, b) = t
                .gaps
                .first()
                .copied()
                .unwrap_or((Param { x: 0.0, q: 0.0 }, Param { x: 0.0, q: 0.0 }));
            self.diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: dropcutter::OFF_PART,
                pointer: format!("{op}/geometry/part"),
                message: format!(
                    "the cutter has no part within its radius along {} stretches of the passes \
                     ({} mm in all), the first from {} mm at {}° to {} mm at {}° of joint \
                     {name}: they are not cut",
                    t.gaps.len(),
                    num(total),
                    num(a.x),
                    num(deg(a.q)),
                    num(b.x),
                    num(deg(b.q)),
                ),
                // Where the first stretch starts, on the stock's reach.
                at: Some(self.turn.tip(a, self.r_s)),
            });
        }
    }

    /// Adds the warning of a trace's lifts (`shank_lift`).
    pub(crate) fn report_lift(&mut self, t: &Traced) {
        let op = &self.ctx.op_pointer;
        let name = &self.turn.name;
        if let Some(l) = t.lift {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: dropcutter::SHANK_LIFT,
                pointer: format!("{op}/tool"),
                message: format!(
                    "the shank and holder, kept outside the stock's reach of {} mm from the \
                     rotary axis, hold the tool up to {} mm above where the cutter would touch \
                     the part ({} cutter locations, the first at {} mm along the axis at {}° of \
                     joint {name}): the part is deeper there than the flute length, and the \
                     flutes leave its surface uncut",
                    num(self.r_s),
                    num(l.most),
                    l.count,
                    num(l.first.x),
                    num(deg(l.first.q)),
                ),
                // The tip at the first lifted cutter location.
                at: Some(self.turn.tip(l.first, self.floor)),
            });
        }
    }

    /// The pose at `at` with the tip `rho` from the axis, its joint angle as its hint.
    fn point(&self, at: Param, rho: f64) -> Result<PosePoint, StrategyError> {
        let w = self
            .turn
            .unit(at.q)
            .ok_or_else(|| self.stop(Stop::NoAxis(at.q), ""))?;
        Ok(PosePoint {
            pose: Pose::new(self.turn.tip(at, rho), w),
            hint: vec![JointHint {
                joint: self.turn.name.clone(),
                deg: deg(at.q),
            }],
        })
    }

    /// A chain through `run` (samples with their tip radii), out at the stock's reach after it;
    /// `material_above` as `PoseChain`'s, for linking's entry. `None` for a run that cuts nothing
    /// (a lone point at or beyond the stock's reach).
    pub(crate) fn chain(
        &self,
        run: &[Sample],
        material_above: f64,
        group: usize,
    ) -> Result<Option<PoseChain>, StrategyError> {
        let r_s = self.r_s;
        let mut points = Vec::new();
        let Some(last) = run.last() else {
            return Ok(None);
        };
        for s in run {
            if let Some(r) = s.rho {
                points.push(self.point(s.at, r)?);
            }
        }
        if let Some(r) = last.rho
            && r < r_s
        {
            points.push(self.point(last.at, r_s)?);
        }
        if points.len() < 2 {
            return Ok(None);
        }
        Ok(Some(PoseChain {
            points,
            bends: Vec::new(),
            feed_scale: Vec::new(),
            group,
            material_above: Some(material_above),
            ..Default::default()
        }))
    }

    /// The finished toolpath, checked on `kin`; `nothing_to_cut` without chains.
    pub(crate) fn finish(
        &self,
        chains: Vec<PoseChain>,
        kin: &KinChain,
    ) -> Result<PoseToolpath, StrategyError> {
        if chains.is_empty() {
            return Err(self.fail(
                code::NOTHING_TO_CUT,
                "/geometry/part",
                "the cutter touches the part nowhere inside the stock".to_owned(),
            ));
        }
        let toolpath = PoseToolpath {
            chains,
            reorder: false,
        };
        toolpath
            .check(kin)
            .map_err(|e| self.fail(code::INVALID_VALUE, "/tool_axis/simultaneous", e))?;
        Ok(toolpath)
    }

    pub(crate) fn turn_name(&self) -> &str {
        &self.turn.name
    }

    /// The point at `at`, `rho` from the axis along its radial tool axis (a diagnostic's place).
    pub(crate) fn place(&self, at: Param, rho: f64) -> Vec3 {
        self.turn.tip(at, rho)
    }

    /// Holds the plan to `n` drop-cutter queries instead of `MAX_DROPS` (tests of the budget).
    #[cfg(test)]
    pub(crate) fn set_budget(&mut self, n: usize) {
        self.budget = n;
    }

    /// The command's cancellation checkpoint.
    pub(crate) fn checkpoint(&self) -> Result<(), StrategyError> {
        self.ctx.checkpoint()
    }

    pub(crate) fn op_pointer(&self) -> &str {
        &self.ctx.op_pointer
    }

    /// The tool centre's extent along the axis.
    pub(crate) fn extent(&self) -> (f64, f64) {
        (self.lo, self.hi)
    }

    /// The radii, from the outside in, at which the radial line at `at`, moved `dx` along the
    /// axis (and kept within the part's extent), crosses the part's surface between the stock's
    /// reach and the axis. A ray cast inwards from twice the stock's reach, each next search
    /// starting `MIN_STEP` past the last crossing (a crossing on a shared edge counts once), at
    /// most one per triangle. The crossings alternate, entering the part and leaving it, whatever
    /// the triangles' winding, where the line is in no face's plane: `Bvh::ray_hit` never meets
    /// a triangle the line grazes in its plane, but it meets the edges of a face whose plane holds
    /// the line (a shoulder's wall) without the line passing through the part. A caller casts
    /// lines at two places along the axis, which no one plane holds both of.
    pub(crate) fn crossings(&self, at: Param, dx: f64) -> Vec<f64> {
        let w = self.turn.axis(at.q);
        let x = (at.x + dx).max(self.lo).min(self.hi);
        let start = self.r_s + self.r_s;
        let mut out = Vec::new();
        let mut from = start;
        for _ in 0..=self.triangles {
            let origin = self.turn.on_axis(x) + w * from;
            let Some(hit) = self.bvh.ray_hit(origin, w * -1.0) else {
                break;
            };
            let r = from - hit.t;
            if r <= 0.0 {
                break;
            }
            if r <= self.r_s {
                out.push(r);
            }
            from = r - surface::MIN_STEP;
            if from <= 0.0 {
                break;
            }
        }
        out
    }
}

/// Plans rotary finishing of `part` (a mesh in the workpiece frame) with the tool of `ctx`,
/// on the machine's kinematic chain `kin` (the setup's, `Machine::setup_chain`), for stock
/// that reaches `stock_r` from the rotary axis (`job::rotary::StockSolid::reach`). The module
/// note has the rules.
pub fn plan(
    p: &RotaryFinish,
    ctx: &Context,
    kin: &KinChain,
    part: &Mesh,
    stock_r: f64,
) -> Result<PosePlan, StrategyError> {
    let kind = Kind {
        what: "rotary finishing",
        at: "/kind/rotary_finish",
        levels: false,
    };
    let mut radial = Radial::prepare(ctx, kind, kin, part, stock_r)?;
    let dia = ctx.tool.effective_diameter();
    if !(p.stepover.is_finite() && p.stepover > 0.0 && p.stepover <= dia) {
        return Err(radial.fail(
            code::INVALID_VALUE,
            &format!("{}/stepover", kind.at),
            format!(
                "{} mm is not above 0 and at most the tool diameter {dia} mm",
                p.stepover
            ),
        ));
    }
    let path = radial.passes(p.passes, p.stepover)?;
    let tip_r = radial.r_s + radial.a_z;
    let scallop = scallop(radial.cutter, p.passes, path.between, tip_r).ok_or_else(|| {
        radial.fail(
            code::INVALID_VALUE,
            &format!("{}/stepover", kind.at),
            format!(
                "passes {} mm apart on the stock's surface ({} mm from the rotary axis) leave \
                 strips between them that the cutter never touches; use a smaller stepover",
                num(p.stepover),
                num(radial.r_s)
            ),
        )
    })?;
    let traced = radial.trace(&path, None, &format!("{}/stepover", kind.at))?;
    radial.report(&traced);
    let mut chains = Vec::new();
    for run in &traced.runs {
        // The chain starts on the surface, under the stock's reach (or beyond it): linking's
        // entry plunges from there at the plunge feed.
        let material_above = run
            .first()
            .and_then(|s| s.rho)
            .map_or(0.0, |r| radial.r_s - r);
        if let Some(c) = radial.chain(run, material_above, chains.len())? {
            chains.push(c);
        }
    }
    let toolpath = radial.finish(chains, kin)?;
    Ok(PosePlan {
        toolpath,
        diagnostics: radial.diagnostics,
        scallop,
    })
}
