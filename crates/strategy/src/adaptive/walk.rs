//! Following a pass within an engagement limit: straight on where the engagement allows, and
//! with corner loops where it would pass the limit.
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
//!   smaller step gives a smaller engagement; the step is halved until the advance and the
//!   loop both measure within the limit, and grows again by half after each success.
//! * Growing: where a full loop would be over the limit at once (the first loop beside a
//!   wall of material, as after an entry), smaller circles through the same point come first,
//!   each the largest that measures within the limit, until the full loop does.
//! * The loops end when the pass ahead (one tool radius of it) measures within the limit.
//!
//! In a corner whose legs the zone's edge follows, the largest circles that fit shrink towards
//! the corner (they are the circles inscribed in it), down to the pass's own corner arc: the
//! progressive loops of Choy and Chan. In a slot, the circles slide along one side: a trochoid-
//! like train. Nothing is assumed about either case; a candidate is cut only after it measured
//! within the limit, so the limit holds for every level move the walk writes, at the samples'
//! spacing. Where neither an advance nor a loop measures within it (no room for a circle, or a
//! dead end), the walk stops and says where (`Walked::Stuck`); the caller reports what stays
//! uncut. This is where the local trochoids of M4.5 take over.
//!
//! The candidates are measured on the material before them (`engagement::along`), which reads
//! at least what cutting them move by move would (a later part of a candidate never meets more
//! material than is there before it). What is cut is taken out of the material with
//! `geom::difference`: a move's swept band, a loop's disc.

use super::Fail;
use super::MAX_LOOPS;
use super::path::MIN_PIECE;
use super::path::Out;
use super::path::Route;
use super::path::Zone;
use super::path::circle;
use super::path::disc;
use crate::engagement;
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
/// An engagement this small (radians) cuts nothing.
pub(super) const NO_CUT: f64 = 1e-9;
/// How much smaller (mm) the removed band is taken when the exact one cannot be taken out:
/// less is removed, so the material is never less than the stock's.
const SHRINK: [f64; 3] = [0.0, 2e-5, 2e-4];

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
    /// of a millimetre.
    pub fn measure(&self, segs: &[Segment]) -> Result<Profile, Fail> {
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
        engagement::along(&self.material, segs, self.radius, sampling).map_err(Fail::from)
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

    /// Takes `band` out of the material, built for a radius smaller by each of `SHRINK` until
    /// the difference can be taken.
    fn remove(&mut self, band: impl Fn(f64) -> Result<Vec<Region>, Fail>) -> Result<(), Fail> {
        let mut last = Fail::Geom("the swept material could not be removed".to_owned());
        for shrink in SHRINK {
            let taken = band(shrink).and_then(|b| {
                pathcraft_geom::difference(&self.material, &b, OffsetLimits::default())
                    .map_err(|e| Fail::Geom(format!("removing the swept material: {e}")))
            });
            match taken {
                Ok(m) => {
                    self.material = m;
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Takes the disc of `radius` around `c` out of the material.
    pub fn remove_disc(&mut self, c: Vec2, radius: f64) -> Result<(), Fail> {
        self.remove(|shrink| Ok(vec![disc(c, radius - shrink)?]))
    }

    /// The feed scale of each of `n` moves with the engagement `p`.
    fn scales(&mut self, p: &Profile, segs: &[Segment]) -> Result<Vec<f64>, Fail> {
        let Some(nominal) = self.nominal else {
            return Ok(vec![1.0; segs.len()]);
        };
        let s = feed::move_scales(p, segs.len(), nominal)
            .map_err(|e| Fail::Geom(format!("feed modulation: {e}")))?;
        for (bound, t) in [
            (&s.at_min, &mut self.tally.at_min),
            (&s.at_max, &mut self.tally.at_max),
        ] {
            t.0 = t.0.saturating_add(bound.moves);
            if t.1.is_none() {
                t.1 = bound.first.and_then(|k| segs.get(k)).map(|g| g.a);
            }
        }
        Ok(s.scales)
    }

    /// Writes `segs`, whose engagement `p` is within the limit, and takes out what they sweep.
    fn commit(&mut self, segs: &[Segment], p: &Profile, out: &mut Out) -> Result<(), Fail> {
        let scales = self.scales(p, segs)?;
        self.tally.max_engagement = self.tally.max_engagement.max(p.max);
        for (seg, scale) in segs.iter().zip(scales) {
            out.push(seg, scale, &mut self.points_left)?;
            let r = self.radius;
            self.remove(|shrink| engagement::swept(seg, r - shrink).map_err(Fail::from))?;
        }
        Ok(())
    }

    /// Writes the loop `arcs` around `c` of radius `r`, whose engagement `p` is within the
    /// limit, and takes out its disc.
    fn commit_loop(
        &mut self,
        c: Vec2,
        r: f64,
        arcs: &[Segment],
        p: &Profile,
        out: &mut Out,
    ) -> Result<(), Fail> {
        self.loops_left = self.loops_left.checked_sub(1).ok_or_else(|| {
            Fail::TooLarge(format!(
                "more than {MAX_LOOPS} loops on one level of a region"
            ))
        })?;
        let scales = self.scales(p, arcs)?;
        self.tally.max_engagement = self.tally.max_engagement.max(p.max);
        self.tally.loops += 1;
        for (seg, scale) in arcs.iter().zip(scales) {
            out.push(seg, scale, &mut self.points_left)?;
        }
        self.remove_disc(c, r + self.radius)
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
                self.commit(piece, &head, out)?;
                s = end;
                continue;
            };
            // On to a little before the place over the limit, then loops.
            let safe = s + over - margin.min(0.5 * over);
            let part = route.sub(s, safe);
            if !part.is_empty() {
                let pp = self.measure(&part)?;
                if self.over_at(&pp).is_none() {
                    self.commit(&part, &pp, out)?;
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
            self.commit(&piece, &pp, out)?;
            *s = s2;
        }
    }

    /// One advance along `route` from `s` with the loop at its end: the largest step, from the
    /// one that worked last down to [`MIN_STEP`], whose advance and loop both measure within
    /// the limit. A loop that would cut nothing is not written; where the zone has no room for
    /// a loop the advance goes alone. `false` when no step does.
    fn slide(&mut self, route: &Route, s: &mut f64, out: &mut Out) -> Result<bool, Fail> {
        let total = route.len();
        let mut step = self.step.max(MIN_STEP).min(total - *s);
        while step >= MIN_STEP.min(total - *s) && step > MIN_PIECE {
            self.check()?;
            let s2 = (*s + step).min(total);
            let piece = route.sub(*s, s2);
            let pp = self.measure(&piece)?;
            if !piece.is_empty() && self.over_at(&pp).is_none() {
                let Some((p2, d2)) = route.at(s2) else {
                    return Ok(false);
                };
                let r2 = self.zone.fit(p2, d2.perp() * self.side, self.loop_radius);
                if r2 < MIN_LOOP_RADIUS {
                    self.commit(&piece, &pp, out)?;
                    *s = s2;
                    return Ok(true);
                }
                let (c, arcs) = circle(p2, d2, self.side, r2);
                let cp = self.measure(&arcs)?;
                if self.over_at(&cp).is_none() {
                    self.commit(&piece, &pp, out)?;
                    if cp.max > NO_CUT {
                        self.commit_loop(c, r2, &arcs, &cp, out)?;
                        self.step = (1.5 * step).min(2.0 * self.loop_radius);
                    }
                    *s = s2;
                    return Ok(true);
                }
            }
            step *= 0.5;
        }
        Ok(false)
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
            self.commit_loop(c, r, &arcs, &cp, out)?;
            if r >= full {
                return Ok(true);
            }
            done = r;
        }
        Ok(false)
    }
}
