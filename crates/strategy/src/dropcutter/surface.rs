//! The cutter-location surface along a pass: drop-cutter samples, the edges of the part's
//! contact found by bisection, and the adaptive refinement that keeps the straight moves between
//! samples on or above the cutter-location surface (the module note of `dropcutter` has the
//! argument).

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use pathcraft_tool::Cutter;

use super::body::HeightGrid;
use super::body::Kind;
use super::body::Material;
use super::body::Piece;
use crate::contact::ContactMask;
use std::collections::BTreeSet;

/// How far (mm) a straight move may dip below the cutter-location surface between two samples:
/// the chordal tolerance. A move is accepted when its mid-point lies within half of it (on a
/// concave stretch the deviation is then at most this everywhere), or when the upper bound over
/// the move lies within it.
pub const CHORD_TOL: f64 = 0.002;
/// Moves are not split below this length (mm); a shorter move that still fails is replaced by a
/// lift over the bound (a vertical move up, a level move, a vertical move down).
pub const MIN_STEP: f64 = 0.002;
/// The recursion bound of the refinement (AGENTS.md rule 3); the halving reaches [`MIN_STEP`]
/// long before it from any sample spacing the strategy uses.
pub(crate) const MAX_DEPTH: usize = 48;
/// The smallest widening (mm) of the cutter for an upper bound; a wider cutter bounds a shorter
/// stretch too.
const MIN_WIDEN: f64 = 1e-4;
/// A point within this distance (mm) of the straight line through its neighbours is dropped.
const COLLINEAR: f64 = 1e-6;
/// How far (mm) the shank and the holder stay above where they would touch the part or the
/// material, along the tool axis, on top of the allowances: more than [`CHORD_TOL`], so that a
/// move dipping that much below the surface between two samples keeps them off the part (a tool
/// lowered by δ from touching enters by at most δ); sideways, between samples, they may graze
/// it by as little as the sample spacing allows the cutter (the module note of `dropcutter`). Not radial: a shank as wide as the cutter
/// would otherwise be held off every wall deeper than the flutes that the cutter itself touches.
pub const BODY_CLEARANCE: f64 = 0.01;
const _: () = assert!(CHORD_TOL < BODY_CLEARANCE);
/// The longest stretch (points) merged into one straight move, which bounds the merge's work.
const MAX_MERGE: usize = 256;

/// Why sampling stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum SurfaceError {
    Drop(DropError),
    /// More drop-cutter queries than the budget allows.
    Budget {
        limit: usize,
    },
}

impl From<DropError> for SurfaceError {
    fn from(e: DropError) -> Self {
        SurfaceError::Drop(e)
    }
}

/// The surface the tool tip may run on: the drop-cutter height of the cutter grown by the radial
/// allowance, raised by the axial allowance, and never below the floor.
pub struct Surface<'a> {
    bvh: &'a Bvh,
    /// The cutter grown by the radial allowance.
    grown: Cutter,
    drop: DropCutter<'a>,
    /// Added to the grown cutter's tip height: the axial allowance (see `grow`).
    lift: f64,
    floor: f64,
    /// Queries left.
    budget: usize,
    limit: usize,
    /// Points raised to the floor: the first one and how many.
    pub floored: Option<(Vec2, usize)>,
    /// Where the passes may cut, by their cutter's contact with the part (a slope range, D160;
    /// `crate::contact`): a sample whose cutter touches the part elsewhere is left out. The
    /// refinement of a move between two kept samples never consults it: its upper bounds and
    /// mid-points are the surface's own, so a stretch outside it between two samples inside it
    /// stays on the surface. `None`: everywhere.
    pub contact: Option<&'a ContactMask>,
    /// What stands before the operation, for a contact on `contact`'s border: kept where the
    /// cutter beyond the border overlaps none of it (D166, [`ContactMask::over_air`]).
    pub border: Option<&'a Material>,
    /// Where the passes may cut by their contact with picked faces (M2m.5, `crate::contact`):
    /// a sample whose cutter touches the part elsewhere, or on the border of the picked faces,
    /// is left out, as one outside `contact` is, with the same refinement between samples.
    /// `None`: everywhere.
    pub faces: Option<&'a ContactMask>,
    /// The labels (picked faces) the kept samples' contacts lie on.
    pub reached: BTreeSet<u32>,
    /// The tool above its flutes (shank, holder), each piece grown by the radial allowance.
    body: Vec<Section<'a>>,
    /// The part's height per cell, which skips a piece where the part stays below it.
    grid: Option<&'a HeightGrid>,
    /// What stands before the operation (stock or in-process material), which the pieces clear
    /// too; `None`: nothing the pieces could reach.
    material: Option<&'a Material>,
    /// Points the shank lifted above the cutter's own height by more than [`CHORD_TOL`]: the
    /// first, how many, and the largest lift.
    pub shank_lift: Option<Lift>,
    /// The same for the holder.
    pub holder_lift: Option<Lift>,
}

/// Where a piece of the tool above its flutes holds the tip above the cutter's own height (the
/// flutes do not reach the part there): the first point, how many points, the largest lift (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lift {
    pub at: Vec2,
    pub count: usize,
    pub most: f64,
}

impl Lift {
    fn add(slot: &mut Option<Lift>, p: Vec2, by: f64) {
        let l = slot.get_or_insert(Lift {
            at: p,
            count: 0,
            most: 0.0,
        });
        l.count = l.count.saturating_add(1);
        l.most = l.most.max(by);
    }

    /// `a`'s lifts followed by `b`'s.
    fn merge(a: Option<Lift>, b: Option<Lift>) -> Option<Lift> {
        match (a, b) {
            (Some(x), Some(y)) => Some(Lift {
                at: x.at,
                count: x.count.saturating_add(y.count),
                most: x.most.max(y.most),
            }),
            (x, y) => x.or(y),
        }
    }
}

/// A piece of the tool above its flutes, ready to drop.
#[derive(Clone, Copy)]
struct Section<'a> {
    /// The piece grown by the radial allowance (its lowest point that far below the piece's).
    grown: Cutter,
    drop: DropCutter<'a>,
    offset: f64,
    kind: Kind,
}

/// The cutter grown by `a` in every direction (its Minkowski sum with a ball of radius `a`): a
/// ball stays a ball, a bull-nose keeps its flat and grows its corner, a flat end mill becomes a
/// bull-nose with corner `a`. Its lowest point lies `a` below the tip of the cutter it grows.
/// `None` for a cone kind grown by more than 0: a cone rounded at its tip edge is no cutter kind;
/// and for a thread mill, which the drop-cutter refuses anyway (`Cutter::is_undercut`).
pub fn grow(c: Cutter, a: f64) -> Option<Cutter> {
    if a <= 0.0 {
        return Some(c);
    }
    match c {
        Cutter::Flat { d } => Some(Cutter::Bull {
            d: d + 2.0 * a,
            r: a,
        }),
        Cutter::Ball { d } => Some(Cutter::Ball { d: d + 2.0 * a }),
        Cutter::Bull { d, r } => Some(Cutter::Bull {
            d: d + 2.0 * a,
            r: r + a,
        }),
        Cutter::Vbit { .. }
        | Cutter::Chamfer { .. }
        | Cutter::Engraver { .. }
        | Cutter::ThreadMill { .. }
        | Cutter::Drill { .. } => None,
    }
}

/// The cutter whose profile is `c`'s moved outwards by `h` > 0 (a flat centre of radius `h`):
/// `profile_h(ρ) = profile(max(0, ρ − h))`. Its drop height at a point bounds `c`'s anywhere
/// within `h` of that point from above.
pub fn widen(c: Cutter, h: f64) -> Cutter {
    match c {
        Cutter::Flat { d } => Cutter::Flat { d: d + 2.0 * h },
        Cutter::Ball { d } => Cutter::Bull {
            d: d + 2.0 * h,
            r: d / 2.0,
        },
        Cutter::Bull { d, r } => Cutter::Bull { d: d + 2.0 * h, r },
        // The tip flat and the body widen by 2h; the flank keeps its angle.
        Cutter::Vbit { d, angle, tip_d } => Cutter::Vbit {
            d: d + 2.0 * h,
            angle,
            tip_d: tip_d + 2.0 * h,
        },
        Cutter::Chamfer { d, angle, tip_d } => Cutter::Chamfer {
            d: d + 2.0 * h,
            angle,
            tip_d: tip_d + 2.0 * h,
        },
        Cutter::Engraver { d, angle, tip_flat } => Cutter::Engraver {
            d: d + 2.0 * h,
            angle,
            tip_flat: tip_flat + 2.0 * h,
        },
        // A drill's point with a centre flat of radius h: the V-bit of its angle with that tip,
        // the same profile.
        Cutter::Drill { d, point_angle } => Cutter::Vbit {
            d: d + 2.0 * h,
            angle: point_angle,
            tip_d: 2.0 * h,
        },
        // Teeth and neck move out by h together; the form, crest and pitch stay.
        Cutter::ThreadMill {
            d,
            form_angle,
            crest_flat,
            crest_r,
            teeth,
            pitch,
            neck_d,
            neck_len,
        } => Cutter::ThreadMill {
            d: d + 2.0 * h,
            form_angle,
            crest_flat,
            crest_r,
            teeth,
            pitch,
            neck_d: neck_d + 2.0 * h,
            neck_len,
        },
    }
}

/// One pass traced over the part: the stretches where the cutter touches it, as tip points with
/// every straight move between them checked, and the stretches where it does not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Traced {
    pub runs: Vec<Vec<Vec3>>,
    /// Whether the first run starts at the pass's start and the last run ends at its end.
    pub from_start: bool,
    pub to_end: bool,
    /// Stretches without contact, from and to.
    pub gaps: Vec<(Vec2, Vec2)>,
}

/// One pass traced by a surface of its own ([`Surface::trace_alone`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Fork {
    pub traced: Traced,
    /// Drop-cutter queries it made.
    pub used: usize,
    /// Its points raised to the floor: the first and how many.
    pub floored: Option<(Vec2, usize)>,
    pub shank_lift: Option<Lift>,
    pub holder_lift: Option<Lift>,
    /// The labels its kept samples' contacts lie on.
    pub reached: BTreeSet<u32>,
}

impl<'a> Surface<'a> {
    /// `allowance_xy` grows the cutter, `allowance_z` is then the tip's height above the grown
    /// cutter's lowest point (see the module note of `dropcutter`).
    pub fn new(
        bvh: &'a Bvh,
        cutter: Cutter,
        allowance_xy: f64,
        allowance_z: f64,
        floor: f64,
        budget: usize,
    ) -> Result<Surface<'a>, SurfaceError> {
        let grown = grow(cutter, allowance_xy).ok_or(DropError::UnsupportedCutter {
            kind: cutter.kind_name(),
        })?;
        let drop = DropCutter::new(bvh, &grown, UnitVec3::Z)?;
        Ok(Surface {
            bvh,
            grown,
            drop,
            lift: allowance_z,
            floor,
            budget,
            limit: budget,
            floored: None,
            contact: None,
            border: None,
            faces: None,
            reached: BTreeSet::new(),
            body: Vec::new(),
            grid: None,
            material: None,
            shank_lift: None,
            holder_lift: None,
        })
    }

    /// Adds the tool above its flutes: the tip then also stays where every one of `pieces` lies
    /// [`BODY_CLEARANCE`] above touching the part (grown by the radial allowance `allowance_xy`
    /// as the cutter is, and lifted by the axial one) and `material`. A piece that can reach
    /// neither the part's nor the material's highest point from the floor is left out; `grid`
    /// skips the others where the part stays below them.
    pub fn with_body(
        mut self,
        pieces: &[Piece],
        allowance_xy: f64,
        grid: &'a HeightGrid,
        material: Option<&'a Material>,
    ) -> Result<Surface<'a>, SurfaceError> {
        let c = BODY_CLEARANCE;
        for p in pieces {
            // The grown piece's lowest point lies `allowance_xy` below the piece's, as the
            // grown cutter's does below the tip; its drop height is at most the part's highest
            // point (every piece is flat-bottomed), so the tip it asks for is at most
            // `grid.max + lift + c − offset`; the material asks for at most
            // `material.max + c − offset`.
            let part = grid.max + self.lift + c > self.floor + p.offset;
            let stock = material.is_some_and(|m| m.max() + c > self.floor + p.offset);
            if !(part || stock) {
                continue;
            }
            let a = allowance_xy;
            let grown = grow(p.cutter, a).unwrap_or_else(|| widen(p.cutter, a));
            let drop = DropCutter::new(self.bvh, &grown, UnitVec3::Z)?;
            self.body.push(Section {
                grown,
                drop,
                offset: p.offset,
                kind: p.kind,
            });
        }
        self.grid = Some(grid);
        self.material = material;
        Ok(self)
    }

    /// The smallest radius of the cutter and the pieces above it that may touch the part (the
    /// sample spacing's bound holds for each).
    pub fn smallest_radius(&self) -> f64 {
        self.body
            .iter()
            .map(|s| s.grown.diameter() / 2.0)
            .fold(self.grown.diameter() / 2.0, f64::min)
    }

    /// The highest tip height the pieces above the flutes ask for at `p`, above `at_least`
    /// (`None`: none asks for more), each widened by `widen_by` (0: the pieces themselves);
    /// with which piece asked for the most. Each piece stays [`BODY_CLEARANCE`] above touching
    /// the part and the material. A piece is skipped where the part (the material) within its reach
    /// stays below what it would need to ask for more; each piece dropped onto the part spends
    /// a query.
    fn body_height(
        &mut self,
        p: Vec2,
        at_least: f64,
        widen_by: f64,
    ) -> Result<Option<(f64, Kind)>, SurfaceError> {
        let c = BODY_CLEARANCE;
        let mut best: Option<(f64, Kind)> = None;
        for i in 0..self.body.len() {
            let Some(&s) = self.body.get(i) else { break };
            let cutter = if widen_by > 0.0 {
                widen(s.grown, widen_by)
            } else {
                s.grown
            };
            let reach = cutter.diameter() / 2.0;
            // The material: a height no material within the piece's reach passes.
            if let Some(m) = self.material {
                let floor = best.map_or(at_least, |b| b.0);
                let needed = floor + s.offset - c;
                if m.quick(p, reach).is_some_and(|t| t > needed)
                    && let Some(t) = m.within(p, reach)
                    && t > needed
                {
                    best = Some((t + c - s.offset, s.kind));
                }
            }
            // The part.
            let floor = best.map_or(at_least, |b| b.0);
            if let Some(grid) = self.grid {
                match grid.max_within(p, reach) {
                    None => continue,
                    Some(top) if top + self.lift + c - s.offset <= floor => continue,
                    Some(_) => {}
                }
            }
            self.spend()?;
            let hit = if widen_by > 0.0 {
                DropCutter::new(self.bvh, &cutter, UnitVec3::Z)?
                    .drop_at(Vec3::new(p.x, p.y, 0.0))?
            } else {
                s.drop.drop_at(Vec3::new(p.x, p.y, 0.0))?
            };
            if let Some(h) = hit {
                let z = h.tip.z + self.lift + c - s.offset;
                if z > floor {
                    best = Some((z, s.kind));
                }
            }
        }
        Ok(best)
    }

    /// The height the pieces above the flutes alone ask for at `p` (never below the floor),
    /// whatever the cutter finds there; `None` where none of them asks for more than the floor.
    fn body_at(&mut self, p: Vec2) -> Result<Option<f64>, SurfaceError> {
        if self.body.is_empty() {
            return Ok(None);
        }
        Ok(self.body_height(p, self.floor, 0.0)?.map(|(z, _)| z))
    }

    /// The cutter (grown by the radial allowance) the surface is dropped with.
    pub fn grown(&self) -> Cutter {
        self.grown
    }

    /// How many drop-cutter queries were made.
    pub fn used(&self) -> usize {
        self.limit - self.budget
    }

    fn spend(&mut self) -> Result<(), SurfaceError> {
        if self.budget == 0 {
            return Err(SurfaceError::Budget { limit: self.limit });
        }
        self.budget -= 1;
        Ok(())
    }

    fn height(&mut self, p: Vec2, tip: Option<f64>, count: bool) -> Option<f64> {
        let z = tip? + self.lift;
        if z < self.floor {
            if count {
                let f = self.floored.get_or_insert((p, 0));
                f.1 += 1;
            }
            return Some(self.floor);
        }
        Some(z)
    }

    /// The tip height at `p`, `None` where the cutter has no part beneath it. The pieces above
    /// the flutes raise it where they would otherwise enter the part, which is counted.
    pub fn at(&mut self, p: Vec2) -> Result<Option<f64>, SurfaceError> {
        Ok(self.at_contact(p)?.map(|(z, _)| z))
    }

    /// [`Surface::at`] with the cutter's own contact with the part (the pieces above the
    /// flutes may hold the tip higher).
    fn at_contact(
        &mut self,
        p: Vec2,
    ) -> Result<Option<(f64, pathcraft_mesh::Contact)>, SurfaceError> {
        self.spend()?;
        let Some(c) = self.drop.drop_at(Vec3::new(p.x, p.y, 0.0))? else {
            return Ok(None);
        };
        let own = c.tip.z;
        let mut tip = own;
        if !self.body.is_empty() {
            // The pieces against the height the tip ends at (the floor included).
            let at_least = (own + self.lift).max(self.floor);
            if let Some((z, kind)) = self.body_height(p, at_least, 0.0)? {
                tip = z - self.lift;
                if z - at_least > CHORD_TOL {
                    let slot = match kind {
                        Kind::Shank => &mut self.shank_lift,
                        Kind::Holder => &mut self.holder_lift,
                    };
                    Lift::add(slot, p, z - at_least);
                }
            }
        }
        Ok(self.height(p, Some(tip), true).map(|z| (z, c)))
    }

    /// An upper bound of the tip height anywhere within `h` of `p` (the widened cutter's drop),
    /// `None` when no part lies within the cutter's reach of that disc.
    pub fn upper(&mut self, p: Vec2, h: f64) -> Result<Option<f64>, SurfaceError> {
        self.spend()?;
        let wide = widen(self.grown, h.max(MIN_WIDEN));
        let c = DropCutter::new(self.bvh, &wide, UnitVec3::Z)?.drop_at(Vec3::new(p.x, p.y, 0.0))?;
        let mut tip = c.map(|c| c.tip.z);
        if !self.body.is_empty() {
            // The widened pieces bound the pieces' heights within h as the widened cutter
            // bounds the cutter's. They count also where the widened cutter has no part within
            // its reach: a stretch between two samples with contact can lose it (a gap shorter
            // than the spacing) while a wider piece still reaches the part or the material.
            let at_least = tip.map_or(self.floor, |own| (own + self.lift).max(self.floor));
            if let Some((z, _)) = self.body_height(p, at_least, h.max(MIN_WIDEN))? {
                tip = Some(z - self.lift);
            }
        }
        Ok(self.height(p, tip, false))
    }

    /// A surface like this one with the whole budget it started with and nothing floored yet:
    /// for tracing one pass apart from the others ([`Surface::trace_alone`]).
    pub fn fork(&self) -> Surface<'a> {
        Surface {
            bvh: self.bvh,
            grown: self.grown,
            drop: self.drop,
            lift: self.lift,
            floor: self.floor,
            budget: self.limit,
            limit: self.limit,
            floored: None,
            contact: self.contact,
            border: self.border,
            faces: self.faces,
            reached: BTreeSet::new(),
            body: self.body.clone(),
            grid: self.grid,
            material: self.material,
            shank_lift: None,
            holder_lift: None,
        }
    }

    /// The pass from `p` to `q` traced by this surface alone, with what it used: `None` when
    /// tracing failed (the caller traces it again in order, which gives the sequential error).
    pub fn trace_alone(mut self, p: Vec2, q: Vec2, spacing: f64) -> Option<Fork> {
        let traced = self.trace(p, q, spacing).ok()?;
        Some(Fork {
            traced,
            used: self.used(),
            floored: self.floored,
            shank_lift: self.shank_lift,
            holder_lift: self.holder_lift,
            reached: self.reached,
        })
    }

    /// Takes a pass traced alone ([`Surface::trace_alone`]) into this surface's account when
    /// tracing it here would have given the same: the budget left covers its queries (and its
    /// sample count, which `trace` checks first). Then its queries are spent and its floored
    /// points counted after those already counted, and the answer is true; otherwise nothing
    /// changes, and the caller traces the pass here instead.
    pub fn absorb(&mut self, p: Vec2, q: Vec2, spacing: f64, f: &Fork) -> bool {
        let n = ((q - p).length() / spacing).ceil().max(1.0);
        if !(n.is_finite() && n < self.budget as f64) || f.used > self.budget {
            return false;
        }
        self.budget -= f.used;
        self.floored = match (self.floored, f.floored) {
            (Some((at, a)), Some((_, b))) => Some((at, a.saturating_add(b))),
            (a, b) => a.or(b),
        };
        self.shank_lift = Lift::merge(self.shank_lift, f.shank_lift);
        self.holder_lift = Lift::merge(self.holder_lift, f.holder_lift);
        self.reached.extend(f.reached.iter().copied());
        true
    }

    /// The pass from `p` to `q`, sampled at most `spacing` apart.
    pub fn trace(&mut self, p: Vec2, q: Vec2, spacing: f64) -> Result<Traced, SurfaceError> {
        let len = (q - p).length();
        let n = (len / spacing).ceil().max(1.0);
        if !(n.is_finite() && n < self.budget as f64) {
            return Err(SurfaceError::Budget { limit: self.limit });
        }
        let n = n as usize;
        let at = |i: usize| {
            if i == n {
                q
            } else {
                p + (q - p) * (i as f64 / n as f64)
            }
        };
        let mut out = Traced::default();
        let mut run: Vec<Vec3> = Vec::new();
        let mut gap_from: Option<Vec2> = None;
        // Whether the gap so far has a point where the cutter has no part beneath it (not only
        // points outside the mask).
        let mut gap_off = false;
        let mut prev: Option<(Vec2, Option<f64>)> = None;
        for i in 0..=n {
            let x = at(i);
            let (z, off) = self.sample(x)?;
            match (prev, z) {
                (None, Some(z)) => {
                    out.from_start = true;
                    run.push(Vec3::new(x.x, x.y, z));
                }
                (None, None) => {
                    gap_from = Some(x);
                    gap_off = off;
                }
                (Some((a, Some(za))), Some(zb)) => {
                    self.refine(
                        Vec3::new(a.x, a.y, za),
                        Vec3::new(x.x, x.y, zb),
                        0,
                        &mut run,
                    )?;
                }
                (Some((a, Some(za))), None) => {
                    // The contact ends between a and x: find its edge, end the run there.
                    let (last, zl, first_off, edge_off) = self.edge(a, za, x)?;
                    gap_off = off || edge_off;
                    self.refine(
                        Vec3::new(a.x, a.y, za),
                        Vec3::new(last.x, last.y, zl),
                        0,
                        &mut run,
                    )?;
                    out.runs.push(std::mem::take(&mut run));
                    gap_from = Some(first_off);
                }
                (Some((a, None)), Some(zb)) => {
                    // The contact starts between a and x.
                    let (first, zf, last_off, edge_off) = self.edge(x, zb, a)?;
                    if let Some(g) = gap_from.take()
                        && (gap_off || edge_off)
                    {
                        out.gaps.push((g, last_off));
                    }
                    run.push(Vec3::new(first.x, first.y, zf));
                    self.refine(
                        Vec3::new(first.x, first.y, zf),
                        Vec3::new(x.x, x.y, zb),
                        0,
                        &mut run,
                    )?;
                }
                (Some((_, None)), None) => gap_off |= off,
            }
            prev = Some((x, z));
        }
        match prev {
            Some((_, Some(_))) => {
                out.to_end = true;
                out.runs.push(run);
            }
            _ => {
                if let Some(g) = gap_from
                    && gap_off
                {
                    out.gaps.push((g, q));
                }
            }
        }
        for r in &mut out.runs {
            *r = merge(r);
        }
        Ok(out)
    }

    /// Bisects between `on` (with contact, height `z`) and `off` (without) down to
    /// [`MIN_STEP`]: the last point with contact, its height, the first point without, and
    /// whether a point without had no part beneath the cutter (rather than lying outside the
    /// mask).
    fn edge(
        &mut self,
        on: Vec2,
        z: f64,
        off: Vec2,
    ) -> Result<(Vec2, f64, Vec2, bool), SurfaceError> {
        let (mut a, mut za, mut b) = (on, z, off);
        let mut off_part = false;
        for _ in 0..MAX_DEPTH {
            if (b - a).length() <= MIN_STEP {
                break;
            }
            let m = (a + b) * 0.5;
            match self.sample(m)? {
                (Some(zm), _) => {
                    a = m;
                    za = zm;
                }
                (None, off) => {
                    b = m;
                    off_part |= off;
                }
            }
        }
        Ok((a, za, b, off_part))
    }

    /// The tip height at `p` where a pass may cut: `None` where the cutter's contact lies
    /// outside `contact` (on its border: unless over air, `border`) or outside `faces`, and
    /// where the cutter has no part beneath it, which the flag tells apart (true: no part). A
    /// kept sample's contact counts the picked faces it lies on as reached, unless the bottom
    /// holds the sample above it.
    fn sample(&mut self, p: Vec2) -> Result<(Option<f64>, bool), SurfaceError> {
        let Some((z, c)) = self.at_contact(p)? else {
            return Ok((None, true));
        };
        if let Some(mask) = self.contact {
            let mut on = mask.labels(&c);
            if on.is_empty()
                && let Some(m) = self.border
            {
                on = mask.over_air(&c, p, self.grown.diameter() / 2.0, z, m);
            }
            if on.is_empty() {
                return Ok((None, false));
            }
        }
        if let Some(mask) = self.faces {
            let on = mask.labels(&c);
            if on.is_empty() {
                return Ok((None, false));
            }
            // A sample the bottom holds up does not touch its contact's face: the face stays
            // unreached, and is said to lie below the bottom.
            if c.tip.z + self.lift >= self.floor {
                self.reached.extend(on);
            }
        }
        Ok((Some(z), false))
    }

    /// Appends the moves from `a` (already in `out`) to `b`: the straight move when it is
    /// within the tolerance, else the two halves at the mid-point's height, and at the shortest
    /// length a lift over the upper bound.
    fn refine(
        &mut self,
        a: Vec3,
        b: Vec3,
        depth: usize,
        out: &mut Vec<Vec3>,
    ) -> Result<(), SurfaceError> {
        let (pa, pb) = (a.xy(), b.xy());
        let len = (pb - pa).length();
        let mid = (pa + pb) * 0.5;
        let low = a.z.min(b.z);
        // The rigorous test: nothing within the move's reach holds the tip above its lowest end
        // (plus the tolerance).
        let bound = self.upper(mid, len / 2.0)?;
        let Some(bound) = bound else {
            out.push(b);
            return Ok(());
        };
        if bound <= low + CHORD_TOL {
            out.push(b);
            return Ok(());
        }
        if len <= MIN_STEP || depth >= MAX_DEPTH {
            // Lift over the bound: up at a, across, down at b. Every point of the level move
            // has its tip at or above the bound of the stretch, and the vertical moves rise above
            // a valid tip height.
            let top = bound.max(a.z).max(b.z);
            if top > a.z {
                out.push(Vec3::new(a.x, a.y, top));
            }
            if top > b.z {
                out.push(Vec3::new(b.x, b.y, top));
            }
            out.push(b);
            return Ok(());
        }
        // The mid-point, on both sides: above the chord it is the concave case's test, below
        // it a valley (safe) or a jump of the surface where the cutter's rim reaches a wall
        // between the mid-point and an end, which only splitting finds.
        let chord = (a.z + b.z) / 2.0;
        let zm = match self.at(mid)? {
            Some(z) if (z - chord).abs() <= CHORD_TOL / 2.0 && self.quarters_hold(a, b)? => {
                out.push(b);
                return Ok(());
            }
            Some(z) => z,
            // No part within the cutter's reach at the mid-point: the chord's height is safe for
            // the cutter there, but the shank and the holder may still reach the part or the
            // material (a gap narrower than the spacing beside a tall wall), so the point rises
            // to their height where that is higher. The halves are checked on their own.
            None => self.body_at(mid)?.map_or(chord, |z| z.max(chord)),
        };
        let m = Vec3::new(mid.x, mid.y, zm);
        self.refine(a, m, depth + 1, out)?;
        self.refine(m, b, depth + 1, out)
    }
}

impl Surface<'_> {
    /// Whether the surface at the quarter points of the move from `a` to `b` lies within half
    /// the tolerance of it too (where the touching point changes inside the move, the deviation
    /// is concave only piecewise, and one mid-point does not see a bulge beside it).
    fn quarters_hold(&mut self, a: Vec3, b: Vec3) -> Result<bool, SurfaceError> {
        for t in [0.25, 0.75] {
            let p = a + (b - a) * t;
            if let Some(z) = self.at(p.xy())?
                && (z - p.z).abs() > CHORD_TOL / 2.0
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Drops the points that lie within [`COLLINEAR`] of the straight move through their
/// neighbours (a flat floor, a plane slope): every dropped point stays that close to the move
/// that replaces it.
pub fn merge(pts: &[Vec3]) -> Vec<Vec3> {
    let mut pts = pts.to_vec();
    pts.dedup();
    let mut out: Vec<Vec3> = Vec::with_capacity(pts.len());
    let mut i = 0;
    while let Some(&a) = pts.get(i) {
        out.push(a);
        let mut j = i + 1;
        // Extend the move from a while every point it skips stays on it.
        while j + 1 < pts.len() && j + 1 - i <= MAX_MERGE {
            let Some(&c) = pts.get(j + 1) else { break };
            let ok = pts
                .get(i + 1..=j)
                .is_some_and(|skipped| skipped.iter().all(|&p| off_line(p, a, c) <= COLLINEAR));
            if !ok {
                break;
            }
            j += 1;
        }
        if j >= pts.len() {
            break;
        }
        i = j;
    }
    out
}

/// The distance from `p` to the segment from `a` to `c`.
fn off_line(p: Vec3, a: Vec3, c: Vec3) -> f64 {
    let d = c - a;
    let dd = d.dot(d);
    if dd <= 0.0 {
        return (p - a).length();
    }
    let t = ((p - a).dot(d) / dd).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}
