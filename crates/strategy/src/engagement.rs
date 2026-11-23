//! The radial engagement of a round tool: the angle of its edge that cuts, at one position and
//! sampled along a path, through a material region.
//!
//! Source: the engagement (immersion) angle of a flat end mill in pocket milling as defined by
//! H. S. Choy and K. W. Chan, "A corner-looping based tool path for pocket milling",
//! Computer-Aided Design 35 (2003) 155–166, and S.-H. Bae, K. Ko, B. H. Kim, B. K. Choi,
//! "Automatic feedrate adjustment for pocket machining", Computer-Aided Design 35 (2003)
//! 495–500: the angle the cutter's circle subtends inside the remaining material on the side
//! the tool moves toward, π for a full slot and arccos(1 − a/r) for a straight cut at radial
//! depth a with a tool of radius r. Circle–line and circle–circle intersections are elementary
//! analytic geometry (the radical line of two circles).
//!
//! **Definition.** A disc of radius r at centre c moves in direction d (in the plane normal to
//! the tool axis). Its front half is the half circle of edge points c + r·u with u·d ≥ 0. An edge
//! point is engaged when the material lies just outside the edge there: the point c + (r + ε)·u
//! lies in the material for a small ε (`OUTSIDE`). For an edge crossing the material boundary
//! this is the usual "inside the material"; where the boundary runs along the edge it decides by
//! the side the material lies on, so a tool sitting at the end of the slot it has cut, whose edge
//! lies on the slot's end circle, reads π for a straight continuation, and material inside the
//! disc (where the tool is) does not count. The engagement is the measure of the engaged front
//! half, in radians (0 to π), with the engaged arcs.
//!
//! It is computed exactly up to rounding: the front half is split at every point where the
//! circle meets a boundary segment (lines and arcs; generous near tangency, since an extra split
//! never changes the result), and each piece is classified at its middle. The boundary is laid
//! out once per material for that (`prepared`), so a measurement visits only what lies near the
//! tool and on the probe's row; a caller with many paths on one material prepares it itself
//! ([`Prepared`], [`along_on`], [`engagement_on`]).
//!
//! **Along a path** the moves (lines and arcs, a `Polyline`'s segments or a `Chain`'s moves
//! projected along the tool axis) are sampled at a stated spacing, both ends of every move
//! included: a vertex is sampled at the end of the move arriving and at the start of the move
//! leaving, each with its own direction. The caller passes the material before the path. With
//! [`along`] it stays fixed; [`along_removing`] measures each move on the material left by the
//! moves before it and then takes out the region the disc sweeps along the move
//! (`geom::difference`). The move's own earlier sweep never reaches into the open front half for
//! straight moves and for arcs of radius at least r, so this is exact there; on an arc tighter
//! than the tool the engagement can read high (never low). A move along the tool axis has no
//! direction across it: it gets no samples (it is listed in `skipped`), and removing it takes
//! out the disc at its point.
//!
//! Angles are radians in the plane's frame, counter-clockwise from +x; all transcendental
//! functions go through `geom::m` (architecture §10).

mod prepared;

use crate::Bend;
use crate::Chain;
use crate::code;
use pathcraft_geom::ArcGeom;
use pathcraft_geom::GeomError;
use pathcraft_geom::MIN_SEGMENT;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
pub use prepared::Prepared;
use prepared::Scratch;
use std::fmt;

/// How far (mm) outside the edge the material is looked for: far above the rounding of the
/// boundaries a removal leaves (below 1e-9 mm), far below any radial depth worth measuring.
const OUTSIDE: f64 = 1e-5;
/// A boundary this close (mm) to touching the circle splits it there.
const TOUCH: f64 = 1e-7;
/// Pieces of the front half narrower than this (radians) are left out.
const MIN_PIECE: f64 = 1e-12;

/// An engaged arc of the tool's edge: from angle `from` counter-clockwise to `to`, radians in the
/// plane's frame (both within a quarter turn of the direction of travel, so `from < to` and they
/// may lie outside (−π, π]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngagedArc {
    pub from: f64,
    pub to: f64,
}

/// The engagement at one tool position.
#[derive(Debug, Clone, PartialEq)]
pub struct Engagement {
    /// The engaged angle of the front half, radians, 0 to π.
    pub angle: f64,
    /// The engaged arcs in counter-clockwise order, disjoint and not touching.
    pub arcs: Vec<EngagedArc>,
}

/// Why an engagement could not be measured.
#[derive(Debug, Clone, PartialEq)]
pub enum EngagementError {
    /// A coordinate, direction, bulge or spacing is NaN or infinite.
    NonFinite { what: &'static str },
    /// The tool radius must be finite and positive.
    BadRadius,
    /// The direction of travel has no length.
    NoDirection,
    /// The sample spacing must be finite and positive.
    BadSpacing,
    /// The path needs more samples than the caller allows.
    TooManySamples { limit: usize },
    /// The chain's moves do not fit its points (`bends`), or an arc has no radius.
    BadChain { what: String },
    /// Only the tool axis +Z is implemented (golden rule 7).
    UnsupportedAxis,
    /// Taking the swept disc out of the material failed.
    Geom(GeomError),
}

impl EngagementError {
    /// The error code a strategy reports it under.
    pub fn code(&self) -> &'static str {
        match self {
            EngagementError::TooManySamples { .. } => code::TOO_LARGE,
            EngagementError::UnsupportedAxis => code::UNSUPPORTED_AXIS_MODE,
            EngagementError::NonFinite { .. }
            | EngagementError::BadRadius
            | EngagementError::NoDirection
            | EngagementError::BadSpacing
            | EngagementError::BadChain { .. }
            | EngagementError::Geom(_) => code::INVALID_VALUE,
        }
    }
}

impl fmt::Display for EngagementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngagementError::NonFinite { what } => write!(f, "the {what} is not finite"),
            EngagementError::BadRadius => write!(f, "the tool radius must be finite and positive"),
            EngagementError::NoDirection => write!(f, "the direction of travel has no length"),
            EngagementError::BadSpacing => {
                write!(f, "the sample spacing must be finite and positive")
            }
            EngagementError::TooManySamples { limit } => {
                write!(
                    f,
                    "measuring the engagement needs more than {limit} samples"
                )
            }
            EngagementError::BadChain { what } => write!(f, "the chain is malformed: {what}"),
            EngagementError::UnsupportedAxis => {
                write!(f, "the engagement is measured for the tool axis +Z only")
            }
            EngagementError::Geom(e) => write!(f, "removing the swept material: {e}"),
        }
    }
}

impl std::error::Error for EngagementError {}

impl From<GeomError> for EngagementError {
    fn from(e: GeomError) -> Self {
        EngagementError::Geom(e)
    }
}

fn check_radius(radius: f64) -> Result<(), EngagementError> {
    if radius.is_finite() && radius > 0.0 {
        Ok(())
    } else {
        Err(EngagementError::BadRadius)
    }
}

/// The engagement of a tool of `radius` at `centre` moving in `direction` (any length but
/// zero) through `material`.
pub fn engagement(
    material: &[Region],
    centre: Vec2,
    direction: Vec2,
    radius: f64,
) -> Result<Engagement, EngagementError> {
    engagement_on(&Prepared::new(material), centre, direction, radius)
}

/// [`engagement`] on prepared material.
pub fn engagement_on(
    material: &Prepared,
    centre: Vec2,
    direction: Vec2,
    radius: f64,
) -> Result<Engagement, EngagementError> {
    if !centre.is_finite() {
        return Err(EngagementError::NonFinite {
            what: "tool centre",
        });
    }
    if !direction.is_finite() {
        return Err(EngagementError::NonFinite { what: "direction" });
    }
    check_radius(radius)?;
    let len = direction.length();
    if !(len.is_normal() && len.is_finite()) {
        return Err(EngagementError::NoDirection);
    }
    let dir = direction * (1.0 / len);
    if !dir.is_finite() {
        return Err(EngagementError::NoDirection);
    }
    Ok(measure(
        material,
        &mut Scratch::default(),
        centre,
        dir,
        radius,
    ))
}

/// The engagement for checked input: `dir` a unit vector.
fn measure(material: &Prepared, scratch: &mut Scratch, c: Vec2, dir: Vec2, r: f64) -> Engagement {
    let nrm = dir.perp();
    let half = m::PI / 2.0;
    let mut cuts: Vec<f64> = vec![-half, half];
    let mut pts = std::mem::take(&mut scratch.points);
    material.near(c, r + TOUCH, |e| {
        pts.clear();
        meet(&e.seg, e.arc, c, r, &mut pts);
        for p in &pts {
            let w = *p - c;
            let phi = m::atan2(w.dot(nrm), w.dot(dir));
            if phi > -half && phi < half {
                cuts.push(phi);
            }
        }
    });
    scratch.points = pts;
    cuts.sort_by(f64::total_cmp);
    let base = m::atan2(dir.y, dir.x);
    let mut arcs: Vec<EngagedArc> = Vec::new();
    let mut angle = 0.0;
    for w in cuts.windows(2) {
        let (Some(&p0), Some(&p1)) = (w.first(), w.get(1)) else {
            continue;
        };
        if p1 - p0 <= MIN_PIECE {
            continue;
        }
        let mid = 0.5 * (p0 + p1);
        let u = dir * m::cos(mid) + nrm * m::sin(mid);
        let probe = c + u * (r + OUTSIDE);
        if !material.contains(probe, scratch) {
            continue;
        }
        angle += p1 - p0;
        match arcs.last_mut() {
            Some(last) if last.to >= base + p0 - 2.0 * MIN_PIECE => last.to = base + p1,
            _ => arcs.push(EngagedArc {
                from: base + p0,
                to: base + p1,
            }),
        }
    }
    Engagement { angle, arcs }
}

/// The points where segment `s` meets the circle of radius `r` around `c`, generously near
/// tangency; for an arc on the circle itself, the arc's ends; and the segment's start when it
/// lies on the circle. `arc` is the segment's `Segment::arc`.
fn meet(s: &Segment, arc: Option<ArcGeom>, c: Vec2, r: f64, out: &mut Vec<Vec2>) {
    if ((s.a - c).length() - r).abs() <= TOUCH {
        out.push(s.a);
    }
    match arc {
        None => {
            let d = s.b - s.a;
            let dd = d.dot(d);
            if dd.is_nan() || dd <= 0.0 {
                return;
            }
            let t0 = (c - s.a).dot(d) / dd;
            let foot = s.a + d * t0;
            let h2 = r * r - (foot - c).dot(foot - c);
            if h2 < -2.0 * r * TOUCH {
                return;
            }
            let h = h2.max(0.0).sqrt() / dd.sqrt();
            let slack = TOUCH / dd.sqrt();
            for t in [t0 - h, t0 + h] {
                if t >= -slack && t <= 1.0 + slack {
                    out.push(s.a + d * t);
                }
            }
        }
        Some(g) => {
            let dc = g.center - c;
            let dist = dc.length();
            if dist <= TOUCH {
                if (g.radius - r).abs() <= TOUCH {
                    out.push(s.a);
                    out.push(s.b);
                }
                return;
            }
            if dist > r + g.radius + TOUCH || dist < (r - g.radius).abs() - TOUCH {
                return;
            }
            let x = (r * r - g.radius * g.radius + dist * dist) / (2.0 * dist);
            let h = (r * r - x * x).max(0.0).sqrt();
            let u = dc * (1.0 / dist);
            let foot = c + u * x;
            for p in [foot + u.perp() * h, foot - u.perp() * h] {
                if on_arc(s, g.center, g.radius, g.sweep, p) {
                    out.push(p);
                }
            }
        }
    }
}

/// Whether `p`, a point on the arc's circle, lies on the arc (generously at its ends).
fn on_arc(s: &Segment, centre: Vec2, radius: f64, sweep: f64, p: Vec2) -> bool {
    let r0 = s.a - centre;
    let rp = p - centre;
    let turn = 2.0 * m::PI;
    let ang = m::atan2(r0.cross(rp), r0.dot(rp));
    let along = if sweep > 0.0 { ang } else { -ang }.rem_euclid(turn);
    let slack = TOUCH / radius;
    along <= sweep.abs() + slack || along >= turn - slack
}

/// How densely a path is sampled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    /// The largest distance (mm) between neighbouring samples of one move.
    pub spacing: f64,
    /// The most samples of the whole path; more is [`EngagementError::TooManySamples`].
    pub max_samples: usize,
}

/// The engagement at one sample of a path.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// The move of the path the sample lies on.
    pub move_index: usize,
    /// The fraction of the move, 0 at its start and 1 at its end.
    pub t: f64,
    /// The length of the path (mm) from its start to the sample.
    pub distance: f64,
    pub centre: Vec2,
    /// The unit direction of travel.
    pub direction: Vec2,
    pub engagement: Engagement,
}

/// The engagement along a path.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub samples: Vec<Sample>,
    /// The largest engagement of any sample, radians; 0 without samples.
    pub max: f64,
    /// The first sample with the largest engagement.
    pub max_at: Option<usize>,
    /// The moves without a direction across the tool axis (no length in the plane), which have
    /// no samples.
    pub skipped: Vec<usize>,
}

/// The engagement along `moves` (the tool centre's path, e.g. a `Polyline`'s segments) of a
/// tool of `radius` through `material`, which stays as it is.
pub fn along(
    material: &[Region],
    moves: &[Segment],
    radius: f64,
    sampling: Sampling,
) -> Result<Profile, EngagementError> {
    along_on(&Prepared::new(material), moves, radius, sampling)
}

/// [`along`] on prepared material.
pub fn along_on(
    material: &Prepared,
    moves: &[Segment],
    radius: f64,
    sampling: Sampling,
) -> Result<Profile, EngagementError> {
    check_radius(radius)?;
    let plan = plan(moves, sampling)?;
    let mut samples = Vec::with_capacity(plan.count);
    let mut scratch = Scratch::default();
    for mv in &plan.moves {
        for k in 0..=mv.steps {
            samples.push(mv.sample(k, material, &mut scratch, radius));
        }
    }
    Ok(profile(samples, plan.skipped))
}

/// Like [`along`], but the material changes as the tool removes it: each move is measured on
/// the material the moves before it leave, then the region its disc sweeps is taken out. Returns
/// the profile and the material after the last move.
pub fn along_removing(
    material: &[Region],
    moves: &[Segment],
    radius: f64,
    sampling: Sampling,
) -> Result<(Profile, Vec<Region>), EngagementError> {
    check_radius(radius)?;
    let plan = plan(moves, sampling)?;
    let mut current = material.to_vec();
    let mut samples = Vec::with_capacity(plan.count);
    let mut planned = plan.moves.iter().peekable();
    let mut scratch = Scratch::default();
    for (i, s) in moves.iter().enumerate() {
        if let Some(mv) = planned.next_if(|mv| mv.index == i) {
            let prepared = Prepared::new(&current);
            for k in 0..=mv.steps {
                samples.push(mv.sample(k, &prepared, &mut scratch, radius));
            }
        }
        current = remove_swept(&current, s, radius)?;
    }
    Ok((profile(samples, plan.skipped), current))
}

/// `material` without the region a disc of `radius` sweeps along the move `s` (its centre's
/// path; a move without length sweeps the disc at its point).
pub fn remove_swept(
    material: &[Region],
    s: &Segment,
    radius: f64,
) -> Result<Vec<Region>, EngagementError> {
    let sw = swept(s, radius)?;
    Ok(pathcraft_geom::difference(
        material,
        &sw,
        OffsetLimits::default(),
    )?)
}

/// The region a disc of `radius` sweeps while its centre follows the move `s`: the points within
/// `radius` of the move. A straight move sweeps two lines and two half circles; an arc's band is
/// the offset of the curve along it and back (`area::curve_band`).
pub fn swept(s: &Segment, radius: f64) -> Result<Vec<Region>, EngagementError> {
    check_radius(radius)?;
    if !s.a.is_finite() || !s.b.is_finite() || !s.bulge.is_finite() {
        return Err(EngagementError::NonFinite { what: "move" });
    }
    let d = s.b - s.a;
    let len = d.length();
    if len < MIN_SEGMENT {
        let e = Vec2::new(radius, 0.0);
        let circle = Polyline::new(
            vec![Vertex::arc(s.a + e, 1.0), Vertex::arc(s.a - e, 1.0)],
            true,
        )?;
        return Ok(vec![Region::new(circle, Vec::new())?]);
    }
    if s.bulge == 0.0 {
        let n = d.perp() * (radius / len);
        let outline = Polyline::new(
            vec![
                Vertex::line(s.a - n),
                Vertex::arc(s.b - n, 1.0),
                Vertex::line(s.b + n),
                Vertex::arc(s.a + n, 1.0),
            ],
            true,
        )?;
        return Ok(vec![Region::new(outline, Vec::new())?]);
    }
    let path = Polyline::new(vec![Vertex::arc(s.a, s.bulge), Vertex::line(s.b)], false)?;
    Ok(crate::area::curve_band(&path, radius)?)
}

/// The moves of `chain` projected along `axis` onto the plane normal to it (v1: +Z only, the
/// plane of x and y). A move along the axis becomes a move without length.
pub fn chain_moves(chain: &Chain, axis: UnitVec3) -> Result<Vec<Segment>, EngagementError> {
    if !axis.approx_eq(UnitVec3::Z, 1e-12) {
        return Err(EngagementError::UnsupportedAxis);
    }
    if !chain.bends_fit() {
        return Err(EngagementError::BadChain {
            what: format!(
                "{} bends for {} points",
                chain.bends.len(),
                chain.points.len()
            ),
        });
    }
    if chain.points.iter().any(|p| !p.is_finite()) {
        return Err(EngagementError::NonFinite {
            what: "chain point",
        });
    }
    let mut out = Vec::with_capacity(chain.points.len().saturating_sub(1));
    for (k, w) in chain.points.windows(2).enumerate() {
        let (Some(a), Some(b)) = (w.first(), w.get(1)) else {
            continue;
        };
        let (a, b) = (a.xy(), b.xy());
        if (b - a).length() < MIN_SEGMENT {
            out.push(Segment {
                a,
                b: a,
                bulge: 0.0,
            });
            continue;
        }
        let bulge = match chain.bend(k) {
            Bend::Straight => 0.0,
            Bend::Arc { center, ccw } => {
                if !center.is_finite() {
                    return Err(EngagementError::NonFinite { what: "arc centre" });
                }
                let c = center.xy();
                let (ra, rb) = (a - c, b - c);
                if ra.length() < MIN_SEGMENT || rb.length() < MIN_SEGMENT {
                    return Err(EngagementError::BadChain {
                        what: format!("move {k} is an arc without radius"),
                    });
                }
                let mut sweep = m::atan2(ra.cross(rb), ra.dot(rb));
                if ccw && sweep <= 0.0 {
                    sweep += 2.0 * m::PI;
                } else if !ccw && sweep >= 0.0 {
                    sweep -= 2.0 * m::PI;
                }
                m::tan(sweep / 4.0)
            }
        };
        out.push(Segment { a, b, bulge });
    }
    Ok(out)
}

/// One move to sample: its geometry and the number of steps between its samples.
struct Planned {
    index: usize,
    seg: Segment,
    /// Centre, radius, start angle and sweep of an arc.
    arc: Option<(Vec2, f64, f64, f64)>,
    length: f64,
    /// Path length before the move.
    before: f64,
    steps: usize,
}

impl Planned {
    fn sample(&self, k: usize, material: &Prepared, scratch: &mut Scratch, radius: f64) -> Sample {
        let t = if self.steps == 0 {
            0.0
        } else {
            k as f64 / self.steps as f64
        };
        let (centre, direction) = match self.arc {
            None => {
                let d = self.seg.b - self.seg.a;
                let at = if k == self.steps {
                    self.seg.b
                } else {
                    self.seg.a + d * t
                };
                (at, d * (1.0 / d.length()))
            }
            Some((c, r, start, sweep)) => {
                let at = if k == 0 {
                    self.seg.a
                } else if k == self.steps {
                    self.seg.b
                } else {
                    let ang = start + sweep * t;
                    c + Vec2::new(m::cos(ang), m::sin(ang)) * r
                };
                let rad = at - c;
                (at, rad.perp() * (sweep.signum() / rad.length()))
            }
        };
        Sample {
            move_index: self.index,
            t,
            distance: self.before + self.length * t,
            centre,
            direction,
            engagement: measure(material, scratch, centre, direction, radius),
        }
    }
}

struct Plan {
    moves: Vec<Planned>,
    skipped: Vec<usize>,
    count: usize,
}

/// Checks the moves and the sampling and lays out the samples, within the sample cap.
fn plan(moves: &[Segment], sampling: Sampling) -> Result<Plan, EngagementError> {
    let spacing = sampling.spacing;
    if spacing.is_nan() || spacing.is_infinite() {
        return Err(EngagementError::NonFinite {
            what: "sample spacing",
        });
    }
    if spacing <= 0.0 {
        return Err(EngagementError::BadSpacing);
    }
    let limit = sampling.max_samples;
    let too_many = EngagementError::TooManySamples { limit };
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    let mut count = 0usize;
    let mut before = 0.0;
    for (index, s) in moves.iter().enumerate() {
        if !s.a.is_finite() || !s.b.is_finite() || !s.bulge.is_finite() {
            return Err(EngagementError::NonFinite { what: "move" });
        }
        if (s.b - s.a).length() < MIN_SEGMENT {
            skipped.push(index);
            continue;
        }
        let arc = s.arc().map(|g| {
            let r0 = s.a - g.center;
            (g.center, g.radius, m::atan2(r0.y, r0.x), g.sweep)
        });
        let length = s.length();
        if !length.is_finite() || arc.is_some_and(|(c, r, ..)| !c.is_finite() || !r.is_finite()) {
            return Err(EngagementError::NonFinite { what: "move" });
        }
        let steps = (length / spacing).ceil().max(1.0);
        if steps.is_nan() || steps >= limit as f64 {
            return Err(too_many);
        }
        let steps = steps as usize;
        count = count
            .checked_add(steps + 1)
            .filter(|&n| n <= limit)
            .ok_or_else(|| too_many.clone())?;
        out.push(Planned {
            index,
            seg: *s,
            arc,
            length,
            before,
            steps,
        });
        before += length;
    }
    Ok(Plan {
        moves: out,
        skipped,
        count,
    })
}

fn profile(samples: Vec<Sample>, skipped: Vec<usize>) -> Profile {
    let mut max = 0.0;
    let mut max_at = None;
    for (i, s) in samples.iter().enumerate() {
        if max_at.is_none() || s.engagement.angle > max {
            max = s.engagement.angle;
            max_at = Some(i);
        }
    }
    Profile {
        samples,
        max,
        max_at,
        skipped,
    }
}

#[cfg(test)]
mod tests;
