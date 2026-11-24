//! Following a pass within an engagement limit: straight on where the engagement allows, with
//! corner loops where it would pass the limit, and as a trochoid where the pass would cut at
//! full width.
//!
//! Source: H. S. Choy and K. W. Chan, "A corner-looping based tool path for pocket milling",
//! Computer-Aided Design 35 (2003) 155–166: bow-like loops are appended to a contour-parallel
//! pass where the cutter contact (the engagement) would rise, and the cutter goes round them so
//! that the material ahead comes off progressively in several passes; the number of loops sets
//! the largest engagement. Here a loop is a full circle tangent to the pass on its inner side,
//! so the path stays tangent-continuous, and the number and spacing of the loops are not taken
//! from the corner's shape but from the engagement itself, measured with `engagement` (the
//! angle of Choy and Chan, and of Bae et al. 2003) on the material the earlier passes and loops
//! left.
//!
//! Source for the trochoid: S. Ibaraki, I. Yamaji, A. Matsubara, "On the removal of critical
//! cutting regions by trochoidal grooving", Precision Engineering 34 (2010) 467–473, of which
//! only the abstract was read: the regions where a contour-parallel path loads the tool too
//! much (sharp corners, narrow slots) are found with the pocket's medial axis and removed by
//! trochoidal grooves along it before the contour-parallel passes are cut. What is built here
//! is that idea with what this module has, not the paper's construction: the critical regions
//! are not extracted beforehand but found by measuring (a pass that would cut over the
//! limit), the groove runs along the innermost pass of a part (in a slot or a neck the pass
//! along the wall, with circles that reach across the part, so their centres lie on its middle
//! line), and the pitch is not computed from a chip model but is the largest advance that
//! measures within the limit. The circle of a trochoid and its pitch are textbook geometry
//! (the path of a point on a circle whose centre advances; here full circles joined by straight
//! advances, which is what the controllers' arcs write).
//!
//! **The walk.** The tool stands on the pass at length s, within the limit. The rest of the
//! current move is measured on the material as it is. Within the limit, it is cut. Otherwise
//! the tool goes on to a little before the first place over the limit (half the tool radius, or
//! half the way when that is nearer) and loops:
//!
//! * A loop at s is the circle through the pass point, tangent to the pass there, with its
//!   centre on the inner side, of the loop radius or the largest radius that keeps it in the
//!   tool-centre zone. The tool leaves the pass along its own direction, goes once round and
//!   is back on the pass, heading along it. It sweeps the whole disc of the loop radius plus
//!   the tool radius (the loop radius is at most the tool radius), which touches the pass's
//!   own reach on its outer side at the pass point.
//! * Sliding: the tool advances along the pass by a step and loops again. What the new loop
//!   cuts is the crescent between its disc and the one before, about as thick as the step, so a
//!   smaller step gives a smaller engagement. The step is the largest found whose advance and
//!   loop both measure within the limit: from a little above the last one down (by 15 %, by
//!   20 %, then by halves), then [`STEP_REFINE`] bisections between the last step over the
//!   limit and the first within it.
//! * Growing: where a full loop would be over the limit at once (the first loop beside a
//!   wall of material, as after an entry), smaller circles through the same point come first,
//!   each the largest that measures within the limit, until the full loop does.
//! * The loops end when the pass ahead (one tool radius of it) measures within the limit.
//!
//! **Corner loops and trochoids.** In a corner whose legs the zone's edge follows, the largest
//! circles that fit shrink towards the corner (they are the circles inscribed in it), down to
//! the pass's own corner arc: the progressive loops of Choy and Chan. Where the pass ahead
//! would cut at full width (material on both sides, as along the first pass of a region and in
//! a slot or a neck), the train of circles is a trochoidal groove, twice the loop radius plus
//! the tool diameter wide, or as wide as the slot. Both are the same circles, placed by the
//! same measurements, and the plan counts them together. What bounds
//! the pitch of a train is not the crescent at its front but the advance: the tool leaves
//! the last circle's disc along the pass and meets the cusp between that disc and the pass's
//! own reach over δ + α (δ = arctan(s/ρ) the turn of the disc's edge over the advance s for
//! circles of radius ρ, α the half angle of the tool's edge outside the disc); for the tool
//! radius R that is about 0.4 R at ρ = R/2 and 0.7 R at ρ = R for a limit of 88.5°, where the
//! front's crescent would allow 0.6 R and 0.7 R. So circles of the tool radius, where they
//! fit, clear the most per length of path (`Adaptive::for_tool` takes them), and circles of
//! one radius do better than large ones in a groove and small ones in the corners (the fronts
//! they leave fit each other). A front of another shape than the circle's does not help in a
//! slot: it would have to meet the wall at an angle, and the tool in that corner reads more
//! than in the cusp a circle leaves.
//!
//! **Bows.** A loop meets material on its front, and again in the cusp shortly before it is
//! back on the pass; between the two its circle runs in cleared space. Where that part turns
//! by a half turn or more, the loop is written as a bow (`bow`): the circle's arcs that meet
//! material, joined the short way by an arc, a line and an arc. The arcs it keeps are measured
//! like the circle's; the way through is measured on the material they leave, and must be
//! within the limit like any move (it reads none where the circle's part read none). A bow
//! whose move measures over the limit is not written; the loop is then the circle. What a bow
//! cuts is taken out by its moves' bands, so the material after it is the material after the
//! circle wherever the circle's skipped part cut nothing.
//!
//! Nothing is assumed about either case; a candidate is cut only after it measured within the
//! limit, so the limit holds for every level move the walk writes, at the samples' spacing.
//! Where neither an advance nor a loop measures within it (no room for a circle of
//! [`MIN_LOOP_RADIUS`], or a dead end), the walk stops and says where (`Walked::Stuck`); the
//! caller reports what stays uncut.
//!
//! **Between the samples.** The samples are a 32nd of the tool radius apart (2° of turn on
//! arcs), and the engagement can change by more than ten degrees over that: where the tool's
//! edge runs into a cusp it rises steeply, and where the edge passes the cusp's tip it falls as
//! steeply (a pass along a wall meeting the scallops a groove left, after a bow), so a peak over
//! the limit can lie between two samples that both read within it. Where the slope beside two
//! samples, carried across the gap between them, would pass the limit (`gap_peak`), the gap
//! gets a sample in its middle, until no gap would or the gaps are [`MIN_SPACING`] long. The
//! margin the plan keeps below the target (`PLAN_MARGIN_DEG`) is for what this still misses: a
//! profile that bends upwards between its samples.
//!
//! The candidates are measured on the material before them (`engagement::along`), which reads
//! at least what cutting them move by move would (a later part of a candidate never meets more
//! material than is there before it). What is cut is taken out of the material with
//! `geom::difference`, exactly: a move's swept band, a circle's disc.

use super::Fail;
use super::MAX_LOOPS;
use super::bow;
use super::bow::Loop;
use super::path::MIN_PIECE;
use super::path::Out;
use super::path::Piece;
use super::path::Route;
use super::path::TAU;
use super::path::Zone;
use super::path::circle;
use super::path::disc;
use super::split;
use crate::engagement;
use crate::engagement::Prepared;
use crate::engagement::Profile;
use crate::engagement::Sampling;
use crate::feed;
use pathcraft_geom::Cancel;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;

/// The smallest loop (mm radius): smaller circles are not written (the posts write arcs from
/// 0.05 mm, `track::ARC_MIN_RADIUS`).
pub const MIN_LOOP_RADIUS: f64 = 0.1;
/// The smallest advance between two loops (mm).
const MIN_STEP: f64 = 0.02;
/// The largest turn (radians) between two engagement samples on an arc: 2°.
const TURN_STEP: f64 = 0.035;
/// The finest spacing (mm) of the engagement samples.
const MIN_SPACING: f64 = 1e-3;
/// Most smallest advances in a row without a loop.
const MAX_CREEP: usize = 64;
/// Most rounds of growing loops at one place.
const MAX_GROW: usize = 64;
/// How far (radians, 6°) a bow keeps to the circle before the first and after the last
/// engagement sample that meets material: three samples' turn.
const BOW_MARGIN: f64 = 0.105;
/// Most rounds of samples added between the samples of one measurement: halving the plan's
/// spacing (a 32nd of the tool radius) this often reaches [`MIN_SPACING`] for tools up to 0.5 m
/// across.
const MAX_REFINE: usize = 14;
/// An engagement this small (radians) cuts nothing.
pub(super) const NO_CUT: f64 = 1e-9;

/// The shares a step over the limit is first cut to, before it is halved.
const STEP_DOWN: [f64; 2] = [0.85, 0.8];
/// Most steps tried between the last over the limit and the first within it.
const STEP_REFINE: usize = 2;
/// The next step to try after one found below a step over the limit, as a multiple of it.
const STEP_UP: f64 = 1.15;

/// The most the engagement may reach between samples `j` and `j + 1` of a profile, as their
/// slopes beside them tell: the sample before carried on with the slope it arrived with, and the
/// sample after carried back with the slope it leaves with. A peak between two samples is a
/// rise into a fall; the rise shows in the slope before, the fall in the slope after. Samples
/// that do not follow each other along the path (two at one vertex) bound nothing.
pub(super) fn gap_peak(samples: &[engagement::Sample], j: usize) -> f64 {
    let (Some(a), Some(b)) = (samples.get(j), samples.get(j + 1)) else {
        return 0.0;
    };
    let h = b.distance - a.distance;
    if h <= 0.0 {
        return 0.0;
    }
    let slope = |p: Option<&engagement::Sample>, q: Option<&engagement::Sample>| match (p, q) {
        (Some(p), Some(q)) if q.distance > p.distance => {
            (q.engagement.angle - p.engagement.angle) / (q.distance - p.distance)
        }
        _ => 0.0,
    };
    let before = j.checked_sub(1).and_then(|i| samples.get(i));
    let rise = slope(before, Some(a)).max(0.0);
    let fall = (-slope(Some(b), samples.get(j + 2))).max(0.0);
    (a.engagement.angle + rise * h).max(b.engagement.angle + fall * h)
}

/// An advance along a pass with the loop at its end, both measured within the limit.
struct Advance {
    step: f64,
    /// The length along the route the advance ends at.
    s2: f64,
    piece: Vec<Segment>,
    pp: Profile,
    /// The loop's centre, radius, arcs and engagement; `None` where the zone has no room.
    turn: Option<(Vec2, f64, [Segment; 4], Profile)>,
}

/// How a walk ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Walked {
    /// At the end of the route.
    Done,
    /// At this length and point of the route, which cannot be followed further within the
    /// limit.
    Stuck(f64, Vec2),
}

/// What the walks of one plan did.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Tally {
    /// The largest engagement of any move written, radians.
    pub max_engagement: f64,
    /// Loops written.
    pub loops: usize,
    /// Moves at feed modulation's lowest and highest scale, and where the first of each starts.
    pub at_min: (usize, Option<Vec2>),
    pub at_max: (usize, Option<Vec2>),
}

/// The tool on the material of one level.
pub(super) struct Walker<'a> {
    pub material: Vec<Region>,
    pub zone: &'a Zone,
    /// The tool radius (mm).
    pub radius: f64,
    /// The engagement no written level move may pass, radians.
    pub limit: f64,
    /// The radius of a full loop (mm), at most the tool radius.
    pub loop_radius: f64,
    /// 1 when the inner side of the passes is on the left of travel, −1 on the right.
    pub side: f64,
    pub sampling: Sampling,
    /// Feed modulation's nominal engagement (radians), when the moves get feed scales.
    pub nominal: Option<f64>,
    pub cancel: &'a Cancel,
    /// Loops and points this plan may still write.
    pub loops_left: usize,
    pub points_left: usize,
    pub tally: Tally,
    /// The advance to try next (mm).
    step: f64,
}

impl<'a> Walker<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        material: Vec<Region>,
        zone: &'a Zone,
        radius: f64,
        limit: f64,
        loop_radius: f64,
        side: f64,
        sampling: Sampling,
        nominal: Option<f64>,
        cancel: &'a Cancel,
    ) -> Walker<'a> {
        Walker {
            material,
            zone,
            radius,
            limit,
            loop_radius,
            side,
            sampling,
            nominal,
            cancel,
            loops_left: MAX_LOOPS,
            points_left: super::MAX_POINTS,
            tally: Tally::default(),
            step: loop_radius * 0.5,
        }
    }

    #[track_caller]
    fn check(&self) -> Result<(), Fail> {
        self.cancel.check().map_err(|_| Fail::Cancelled)
    }

    /// The engagement along `segs` on the material as it is. Along an arc the samples are at
    /// most [`TURN_STEP`] of turn apart: on a tight arc the engagement changes within a fraction
    /// of a millimetre. Gaps the limit may be passed in get samples of their own (`refined`).
    pub fn measure(&self, segs: &[Segment]) -> Result<Profile, Fail> {
        self.measure_on(&self.material, segs)
    }

    /// [`Walker::measure`] on `material`.
    fn measure_on(&self, material: &[Region], segs: &[Segment]) -> Result<Profile, Fail> {
        let tightest = segs
            .iter()
            .filter_map(|s| s.arc())
            .map(|g| g.radius)
            .fold(f64::INFINITY, f64::min);
        let sampling = Sampling {
            spacing: self
                .sampling
                .spacing
                .min(tightest * TURN_STEP)
                .max(MIN_SPACING),
            ..self.sampling
        };
        let material = Prepared::new(material);
        let profile = engagement::along_on(&material, segs, self.radius, sampling)?;
        self.refined(&material, segs, profile)
    }

    /// `profile` of `segs` on `material` with samples added where its engagement may pass the
    /// limit between two samples within it: where the slope beside them, carried across the
    /// gap, would take it over (`gap_peak`), a sample in the middle, until no gap would or the
    /// gaps are [`MIN_SPACING`] long.
    fn refined(
        &self,
        material: &Prepared,
        segs: &[Segment],
        profile: Profile,
    ) -> Result<Profile, Fail> {
        let mut samples = profile.samples;
        let mut budget = self.sampling.max_samples.saturating_sub(samples.len());
        for _ in 0..MAX_REFINE {
            let mut added = Vec::new();
            for j in 0..samples.len().saturating_sub(1) {
                if gap_peak(&samples, j) <= self.limit {
                    continue;
                }
                let (Some(a), Some(b)) = (samples.get(j), samples.get(j + 1)) else {
                    continue;
                };
                if a.engagement.angle > self.limit || b.engagement.angle > self.limit {
                    continue;
                }
                let piece = segs.get(a.move_index).copied().and_then(Piece::new);
                let Some(piece) = piece.filter(|_| a.move_index == b.move_index) else {
                    continue;
                };
                if b.distance - a.distance < 2.0 * MIN_SPACING {
                    continue;
                }
                budget = budget.checked_sub(1).ok_or(Fail::Engagement(
                    engagement::EngagementError::TooManySamples {
                        limit: self.sampling.max_samples,
                    },
                ))?;
                let t = 0.5 * (a.t + b.t);
                let (centre, direction) = (piece.point(t), piece.dir(t));
                added.push((
                    j + 1,
                    engagement::Sample {
                        move_index: a.move_index,
                        t,
                        distance: 0.5 * (a.distance + b.distance),
                        centre,
                        direction,
                        engagement: engagement::engagement_on(
                            material,
                            centre,
                            direction,
                            self.radius,
                        )?,
                    },
                ));
            }
            if added.is_empty() {
                break;
            }
            let mut merged = Vec::with_capacity(samples.len() + added.len());
            let mut next = added.into_iter().peekable();
            for (i, s) in samples.into_iter().enumerate() {
                while let Some((_, x)) = next.next_if(|(at, _)| *at == i) {
                    merged.push(x);
                }
                merged.push(s);
            }
            samples = merged;
        }
        let mut max = 0.0;
        let mut max_at = None;
        for (i, s) in samples.iter().enumerate() {
            if max_at.is_none() || s.engagement.angle > max {
                max = s.engagement.angle;
                max_at = Some(i);
            }
        }
        Ok(Profile {
            samples,
            max,
            max_at,
            skipped: profile.skipped,
        })
    }

    /// The path length at which `p` first passes the limit.
    fn over_at(&self, p: &Profile) -> Option<f64> {
        if p.max <= self.limit {
            return None;
        }
        p.samples
            .iter()
            .find(|s| s.engagement.angle > self.limit)
            .map(|s| s.distance)
    }

    /// `material` less `band`.
    fn less(material: &[Region], band: &[Region]) -> Result<Vec<Region>, Fail> {
        pathcraft_geom::difference(material, band, OffsetLimits::default())
            .map_err(|e| Fail::Geom(format!("removing the swept material: {e}")))
    }

    /// The material less what the tool sweeps along `segs`: each move's exact band.
    fn without(&self, segs: &[Segment]) -> Result<Vec<Region>, Fail> {
        self.without_of(&self.material, segs)
    }

    /// `from` less what the tool sweeps along `segs`: each move's exact band.
    fn without_of(&self, from: &[Region], segs: &[Segment]) -> Result<Vec<Region>, Fail> {
        let mut material = None;
        for seg in segs {
            let band = engagement::swept(seg, self.radius)?;
            material = Some(Self::less(material.as_deref().unwrap_or(from), &band)?);
        }
        Ok(material.unwrap_or_else(|| from.to_vec()))
    }

    /// The bow in place of the loop `lp`, whose circle has the engagement `cp` on the material
    /// as it is: its moves, their engagement and the material after them, `start` being the
    /// material the loop starts on (the walk's less the advance before the loop). `None` when
    /// the circle has no part in cleared space long enough to shorten, or a move of the bow
    /// measures over the limit; the loop is then the circle.
    ///
    /// The circle's arcs are measured on the material as it is, like the circle; the way
    /// through on what the arcs before it leave, since it starts where they have just cut.
    #[allow(clippy::type_complexity)]
    fn bow(
        &self,
        lp: &Loop,
        cp: &Profile,
        start: &[Region],
    ) -> Result<Option<(Vec<Segment>, Profile, Vec<Region>)>, Fail> {
        // The longest part of the circle on which no sample meets material.
        let mut gap = (0.0, 0.0);
        let mut last = 0.0;
        let turns = cp
            .samples
            .iter()
            .filter(|x| x.engagement.angle > NO_CUT)
            .map(|x| x.distance / lp.radius)
            .chain(std::iter::once(TAU));
        for turn in turns {
            if turn - last > gap.1 - gap.0 {
                gap = (last, turn);
            }
            last = turn;
        }
        // It is left a margin after the last such sample and joined a margin before the next;
        // at the circle's own start and end there is none to keep.
        let from = if gap.0 > 0.0 { gap.0 + BOW_MARGIN } else { 0.0 };
        let to = if gap.1 < TAU { gap.1 - BOW_MARGIN } else { TAU };
        let Some(b) = bow::bow(lp, from, to) else {
            return Ok(None);
        };
        let mut material = self.without_of(start, &b.before)?;
        let mut parts = Vec::with_capacity(3);
        for (segs, on_cut) in [(&b.before, false), (&b.through, true), (&b.after, false)] {
            if segs.is_empty() {
                continue;
            }
            let profile = if on_cut {
                self.measure_on(&material, segs)?
            } else {
                self.measure(segs)?
            };
            if self.over_at(&profile).is_some() {
                return Ok(None);
            }
            if on_cut && profile.max > NO_CUT {
                material = self.without_of(&material, segs)?;
            }
            parts.push((segs, profile));
        }
        material = self.without_of(&material, &b.after)?;
        let mut segs = Vec::new();
        let mut samples = Vec::new();
        let mut max: f64 = 0.0;
        for (part, profile) in parts {
            let moves = segs.len();
            samples.extend(profile.samples.into_iter().map(|x| engagement::Sample {
                move_index: x.move_index + moves,
                ..x
            }));
            max = max.max(profile.max);
            segs.extend(part.iter().copied());
        }
        let profile = Profile {
            samples,
            max,
            max_at: None,
            skipped: Vec::new(),
        };
        Ok(Some((segs, profile, material)))
    }

    /// Takes the disc of `radius` around `c` out of the material.
    pub fn remove_disc(&mut self, c: Vec2, radius: f64) -> Result<(), Fail> {
        self.material = Self::less(&self.material, &[disc(c, radius)?])?;
        Ok(())
    }

    /// `segs` with the engagement `p` as the moves to write, each with its feed scale: with
    /// feed modulation they are cut where their chip load changes (`split`).
    fn loaded(&mut self, segs: &[Segment], p: &Profile) -> Result<(Vec<Segment>, Vec<f64>), Fail> {
        let Some(nominal) = self.nominal else {
            return Ok((segs.to_vec(), vec![1.0; segs.len()]));
        };
        let (parts, profile) = split::by_load(segs, p, nominal, self.radius);
        let s = feed::move_scales(&profile, parts.len(), nominal)
            .map_err(|e| Fail::Geom(format!("feed modulation: {e}")))?;
        for (bound, t) in [
            (&s.at_min, &mut self.tally.at_min),
            (&s.at_max, &mut self.tally.at_max),
        ] {
            t.0 = t.0.saturating_add(bound.moves);
            if t.1.is_none() {
                t.1 = bound.first.and_then(|k| parts.get(k)).map(|g| g.a);
            }
        }
        Ok((parts, s.scales))
    }

    /// Writes `segs`, whose engagement `p` is within the limit; `after` is the material less
    /// what they sweep.
    fn commit(
        &mut self,
        segs: &[Segment],
        p: &Profile,
        after: Vec<Region>,
        out: &mut Out,
    ) -> Result<(), Fail> {
        let (parts, scales) = self.loaded(segs, p)?;
        self.tally.max_engagement = self.tally.max_engagement.max(p.max);
        for (part, scale) in parts.iter().zip(scales) {
            out.push(part, scale, &mut self.points_left)?;
        }
        self.material = after;
        Ok(())
    }

    /// Writes `segs`, whose engagement `p` is within the limit, and takes out what they sweep.
    fn cut(&mut self, segs: &[Segment], p: &Profile, out: &mut Out) -> Result<(), Fail> {
        let after = self.without(segs)?;
        self.commit(segs, p, after, out)
    }

    /// Writes the loop `arcs` around `c` of radius `r`, whose engagement `p` is within the
    /// limit; `after` is the material less its disc.
    fn commit_loop(
        &mut self,
        arcs: &[Segment],
        p: &Profile,
        after: Vec<Region>,
        out: &mut Out,
    ) -> Result<(), Fail> {
        self.loops_left = self.loops_left.checked_sub(1).ok_or_else(|| {
            Fail::TooLarge(format!(
                "more than {MAX_LOOPS} loops on one level of a region"
            ))
        })?;
        let (parts, scales) = self.loaded(arcs, p)?;
        self.tally.max_engagement = self.tally.max_engagement.max(p.max);
        self.tally.loops += 1;
        for (part, scale) in parts.iter().zip(scales) {
            out.push(part, scale, &mut self.points_left)?;
        }
        self.material = after;
        Ok(())
    }

    /// Follows `route` from its start, where the tool stands, to its end, writing to `out`.
    pub fn walk(&mut self, route: &Route, out: &mut Out) -> Result<Walked, Fail> {
        let total = route.len();
        let margin = 0.5 * self.radius;
        let mut s = 0.0;
        loop {
            if s >= total - MIN_PIECE {
                return Ok(Walked::Done);
            }
            self.check()?;
            // The rest of the current move, and a margin beyond it: the tool must not arrive
            // at the move's end in a dead end.
            let end = route.piece_end(s).min(total);
            let window = route.sub(s, (end + margin).min(total));
            if window.is_empty() {
                s = end;
                continue;
            }
            let prof = self.measure(&window)?;
            let Some(over) = self.over_at(&prof) else {
                let n = route.sub(s, end).len().min(window.len());
                let piece = window.get(..n).unwrap_or_default();
                let head: Vec<_> = prof
                    .samples
                    .into_iter()
                    .filter(|x| x.move_index < n)
                    .collect();
                let max = head.iter().map(|x| x.engagement.angle).fold(0.0, f64::max);
                let head = Profile {
                    samples: head,
                    max,
                    max_at: None,
                    skipped: Vec::new(),
                };
                self.cut(piece, &head, out)?;
                s = end;
                continue;
            };
            // On to a little before the place over the limit, then loops.
            let safe = s + over - margin.min(0.5 * over);
            let part = route.sub(s, safe);
            if !part.is_empty() {
                let pp = self.measure(&part)?;
                if self.over_at(&pp).is_none() {
                    self.cut(&part, &pp, out)?;
                    s = safe;
                }
            }
            if let Some(at) = self.loops(route, &mut s, out)? {
                return Ok(Walked::Stuck(s, at));
            }
        }
    }

    /// Loops along `route` from length `s` until the pass ahead is within the limit (`None`,
    /// with `s` moved on), or to where nothing more measures within it (the point).
    fn loops(&mut self, route: &Route, s: &mut f64, out: &mut Out) -> Result<Option<Vec2>, Fail> {
        let total = route.len();
        let mut crept = 0usize;
        loop {
            self.check()?;
            if *s >= total - MIN_PIECE {
                return Ok(None);
            }
            let ahead = route.sub(*s, (*s + self.radius).min(total));
            let la = self.measure(&ahead)?;
            if self.over_at(&la).is_none() {
                return Ok(None);
            }
            self.loops_left = self.loops_left.checked_sub(1).ok_or_else(|| {
                Fail::TooLarge(format!(
                    "more than {MAX_LOOPS} loops on one level of a region"
                ))
            })?;
            if self.slide(route, s, out)? {
                crept = 0;
                continue;
            }
            // No advance measures within the limit with its loop: smaller loops here first.
            if self.grow(route, *s, out)? && self.slide(route, s, out)? {
                crept = 0;
                continue;
            }
            // The smallest advance alone, as long as that leads somewhere.
            let s2 = (*s + MIN_STEP).min(total);
            let piece = route.sub(*s, s2);
            let pp = self.measure(&piece)?;
            crept += 1;
            if piece.is_empty() || self.over_at(&pp).is_some() || crept > MAX_CREEP {
                return Ok(route.at(*s).map(|(p, _)| p));
            }
            self.cut(&piece, &pp, out)?;
            *s = s2;
        }
    }

    /// The advance along `route` from `s` by `step` with the loop at its end, when both measure
    /// within the limit. Where the zone has no room for a loop the advance goes alone.
    fn candidate(&self, route: &Route, s: f64, step: f64) -> Result<Option<Advance>, Fail> {
        let s2 = (s + step).min(route.len());
        let piece = route.sub(s, s2);
        if piece.is_empty() {
            return Ok(None);
        }
        let pp = self.measure(&piece)?;
        if self.over_at(&pp).is_some() {
            return Ok(None);
        }
        let Some((p2, d2)) = route.at(s2) else {
            return Ok(None);
        };
        let r2 = self.zone.fit(p2, d2.perp() * self.side, self.loop_radius);
        if r2 < MIN_LOOP_RADIUS {
            return Ok(Some(Advance {
                step,
                s2,
                piece,
                pp,
                turn: None,
            }));
        }
        let (c, arcs) = circle(p2, d2, self.side, r2);
        let cp = self.measure(&arcs)?;
        if self.over_at(&cp).is_some() {
            return Ok(None);
        }
        Ok(Some(Advance {
            step,
            s2,
            piece,
            pp,
            turn: Some((c, r2, arcs, cp)),
        }))
    }

    /// The advance along `route` from `s` with the loop at its end, with the largest step
    /// found whose advance and loop both measure within the limit, and the last step tried
    /// that was over it: looked for from a little above the step that worked last down to
    /// [`MIN_STEP`], and then between the last step over the limit and the first within it.
    #[allow(clippy::type_complexity)]
    fn search(&self, route: &Route, s: f64) -> Result<Option<(Advance, Option<f64>)>, Fail> {
        let s = &s;
        let most = route.len() - *s;
        let least = MIN_STEP.min(most);
        let mut step = self.step.max(MIN_STEP).min(most);
        let mut over = None;
        let mut found = None;
        let mut tries = 0usize;
        while step >= least && step > MIN_PIECE {
            self.check()?;
            if let Some(a) = self.candidate(route, *s, step)? {
                found = Some(a);
                break;
            }
            over = Some(step);
            // First a little less, then by halves.
            step *= STEP_DOWN.get(tries).copied().unwrap_or(0.5);
            tries += 1;
        }
        let Some(mut best) = found else {
            return Ok(None);
        };
        if let Some(mut hi) = over {
            for _ in 0..STEP_REFINE {
                self.check()?;
                let mid = 0.5 * (best.step + hi);
                if hi - best.step < MIN_STEP {
                    break;
                }
                match self.candidate(route, *s, mid)? {
                    Some(a) => best = a,
                    None => hi = mid,
                }
            }
        }
        Ok(Some((best, over)))
    }

    /// One advance along `route` from `s` with the loop at its end: the largest step found
    /// whose advance and loop both measure within the limit, looked for from a little above the
    /// one that worked last down to [`MIN_STEP`], and then between the last step over the limit
    /// and the first within it. A loop that would cut nothing is not written. `false` when no
    /// step does.
    fn slide(&mut self, route: &Route, s: &mut f64, out: &mut Out) -> Result<bool, Fail> {
        let Some((best, over)) = self.search(route, *s)? else {
            return Ok(false);
        };
        let after_piece = self.without(&best.piece)?;
        let turn = match &best.turn {
            Some((c, r, arcs, cp)) if cp.max > NO_CUT => {
                let lp = route.at(best.s2).map(|(p, d)| Loop {
                    p,
                    d,
                    side: self.side,
                    radius: *r,
                });
                let bowed = match lp {
                    Some(lp) => self.bow(&lp, cp, &after_piece)?,
                    None => None,
                };
                Some(match bowed {
                    Some(b) => b,
                    None => (
                        arcs.to_vec(),
                        cp.clone(),
                        Self::less(&after_piece, &[disc(*c, *r + self.radius)?])?,
                    ),
                })
            }
            _ => None,
        };
        self.commit(&best.piece, &best.pp, after_piece, out)?;
        if let Some((moves, profile, after)) = turn {
            self.commit_loop(&moves, &profile, after, out)?;
            let grow = if over.is_some() { STEP_UP } else { 1.5 };
            self.step = (grow * best.step).min(2.0 * self.loop_radius);
        }
        *s = best.s2;
        Ok(true)
    }

    /// A full loop at length `s` of `route`, after the smaller ones it needs. `false` when no
    /// loop fits or measures within the limit; what was written stays.
    fn grow(&mut self, route: &Route, s: f64, out: &mut Out) -> Result<bool, Fail> {
        let Some((p, d)) = route.at(s) else {
            return Ok(false);
        };
        let full = self.zone.fit(p, d.perp() * self.side, self.loop_radius);
        if full < MIN_LOOP_RADIUS {
            return Ok(false);
        }
        let mut done = 0.0;
        for _ in 0..MAX_GROW {
            self.check()?;
            let mut next = None;
            // From the full loop down by halves of what is missing, at last the smallest loop.
            for halvings in 0..=10 {
                let r = if halvings == 10 {
                    MIN_LOOP_RADIUS
                } else {
                    done + (full - done) / f64::from(1u32 << halvings)
                };
                if r < MIN_LOOP_RADIUS || r - done < 1e-3 {
                    continue;
                }
                let (c, arcs) = circle(p, d, self.side, r);
                let cp = self.measure(&arcs)?;
                if self.over_at(&cp).is_none() {
                    next = Some((r, c, arcs, cp));
                    break;
                }
            }
            let Some((r, c, arcs, cp)) = next else {
                return Ok(false);
            };
            let lp = Loop {
                p,
                d,
                side: self.side,
                radius: r,
            };
            match self.bow(&lp, &cp, &self.material)? {
                Some((moves, profile, after)) => self.commit_loop(&moves, &profile, after, out)?,
                None => {
                    let after = Self::less(&self.material, &[disc(c, r + self.radius)?])?;
                    self.commit_loop(&arcs, &cp, after, out)?;
                }
            }
            if r >= full {
                return Ok(true);
            }
            done = r;
        }
        Ok(false)
    }
}
