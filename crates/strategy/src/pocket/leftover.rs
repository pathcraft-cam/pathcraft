//! Rest pocketing (`pocket.rest`): clear only the material the earlier operations of the setup
//! left inside the pocket's regions, level by level, with the pocket's own passes.
//!
//! Source: rest machining as the difference of the stock after the previous tool and the set the
//! new tool reaches, in mathematical morphology (J. Serra, "Image Analysis and Mathematical
//! Morphology", Academic Press 1982, ch. II: dilation, opening). The passes that clear each piece
//! are the pocket's offset or zigzag passes (M. Held, "On the Computational Geometry of Pocket
//! Machining", LNCS 500, Springer 1991, ch. 1–2).
//!
//! At a level z, with M the in-process material's section there (`material::InProcess`, which
//! holds the true section and at most [`TOL`] more), T the pocket's regions less `allowance_xy`
//! and Z the zone (where the tool centre may go, `pocket::zone`), for a tool of radius r:
//!
//! * the leftover is L = M ∩ T. Its opening by [`TOL`] keeps what is at least 2·TOL wide: the
//!   model's tolerance band along walls an earlier pass followed is at most TOL plus the wall
//!   margin wide, and goes; so do the thin tips where a leftover fillet meets a wall (less than
//!   2·TOL thick, at most the oracle's leftover limit). Pieces of the opening smaller than
//!   [`rest::MIN_AREA`](crate::rest::MIN_AREA) are crumbs, left uncut and reported. What stays is
//!   K;
//! * the tool centre clears C = Z ∩ (K ⊕ (r + o)): every centre of the zone whose disc comes
//!   within the overlap o ([`overlap`]) of K. A disc that touches K at all has its centre in C,
//!   so passes that cover C sweep every point of K the tool can reach (K ∩ (Z ⊕ r)), and run o
//!   beyond its edge, which also takes the tips the opening trimmed. C lies in Z, so the tool
//!   centre never leaves the zone;
//! * what the level leaves of L (the opening's residue and the crumbs, D = L − K) stands up to
//!   unknown heights, so the next levels' entries measure their material top against it
//!   ([`Level::clear_of`]).

use crate::rest;
use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::difference;
use pathcraft_geom::offset_loops;
use pathcraft_geom::regions_from_loops;

/// The tolerance (mm) of the in-process material's sections a rest pocket reads, and the radius
/// of the opening that drops the model's tolerance band.
pub const TOL: f64 = 0.01;
/// The most overlap (mm) passes run beyond the leftover's edge.
pub const MAX_OVERLAP: f64 = 0.5;
/// How closely (mm) the leftover's boundaries are linearised to measure entries against them.
const LIN_TOL: f64 = 1e-4;
/// The most points of one level's linearised leftover.
const MAX_LIN_POINTS: usize = 2_000_000;

/// How far (mm) a rest pass of a tool of diameter `d` runs beyond the edge of the leftover: a
/// tenth of the diameter, at most [`MAX_OVERLAP`] (and so at most the stepover's scale: a pass
/// grows the cleared area by no more than a fifth of its radius).
pub fn overlap(d: f64) -> f64 {
    (0.1 * d).min(MAX_OVERLAP)
}

/// What a rest pocket does at one level of one region.
#[derive(Debug, Clone, Default)]
pub struct Level {
    /// The pieces of the tool-centre area C to clear, each inside the zone.
    pub pieces: Vec<Region>,
    /// The crumbs left uncut: a point of each and its area (mm²).
    pub crumbs: Vec<(Vec2, f64)>,
    /// The boundary edges of what the level leaves of the leftover (D), and its regions.
    left_edges: Vec<(Vec2, Vec2)>,
    left: Vec<Region>,
    left_box: Option<Aabb2>,
}

impl Level {
    /// Whether no leftover this level leaves comes closer than `reach` (mm) to `p`: no point of
    /// D lies inside the disc of radius `reach` around `p` (measured on D's boundary,
    /// linearised within [`LIN_TOL`], which the test adds to `reach`).
    pub fn clear_of(&self, p: Vec2, reach: f64) -> bool {
        let Some(bb) = self.left_box else {
            return true;
        };
        let reach = reach + LIN_TOL;
        if p.x < bb.min.x - reach
            || p.x > bb.max.x + reach
            || p.y < bb.min.y - reach
            || p.y > bb.max.y + reach
        {
            return true;
        }
        if self.left.iter().any(|r| r.contains(p)) {
            return false;
        }
        self.left_edges
            .iter()
            .all(|&(a, b)| seg_dist(p, a, b) >= reach)
    }
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// The points of `a` that are also in `b`: a − (a − b).
pub(super) fn intersect(a: &[Region], b: &[Region]) -> Result<Vec<Region>, GeomError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    let outside = difference(a, b, OffsetLimits::default())?;
    difference(a, &outside, OffsetLimits::default())
}

/// The regions `set` grown by `r` (mm), merged where they meet.
pub(super) fn grow(set: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let boundaries: Vec<Polyline> = set
        .iter()
        .flat_map(|z| std::iter::once(z.outer()).chain(z.holes()).cloned())
        .collect();
    if boundaries.is_empty() {
        return Ok(Vec::new());
    }
    // Every boundary has its region on the left: growing moves them to the right.
    regions_from_loops(&offset_loops(&boundaries, -r, OffsetLimits::default())?)
}

/// The rest pocket's work at one level: `target` is the region less the allowance, `zone` where
/// the tool centre may go, `material` the in-process section at the level (tolerance [`TOL`]),
/// `r` the tool radius and `o` the overlap.
pub fn level(
    target: &[Region],
    zone: &[Region],
    material: &[Region],
    r: f64,
    o: f64,
) -> Result<Level, GeomError> {
    let leftover = intersect(target, material)?;
    if leftover.is_empty() {
        return Ok(Level::default());
    }
    let mut keep = Vec::new();
    let mut crumbs = Vec::new();
    for piece in rest::opening(&leftover, TOL)? {
        let area = piece.area();
        if area >= rest::MIN_AREA {
            keep.push(piece);
        } else if area > 0.0 {
            let bb = piece.bbox();
            crumbs.push(((bb.min + bb.max) * 0.5, area));
        }
    }
    let left = difference(&leftover, &keep, OffsetLimits::default())?;
    let mut left_edges = Vec::new();
    let mut budget = MAX_LIN_POINTS;
    for b in left
        .iter()
        .flat_map(|z| std::iter::once(z.outer()).chain(z.holes()))
    {
        let pts = b.linearize(LIN_TOL, budget)?;
        budget = budget.saturating_sub(pts.len());
        let n = pts.len();
        for i in 0..n {
            if let (Some(&a), Some(&c)) = (pts.get(i), pts.get((i + 1) % n)) {
                left_edges.push((a, c));
            }
        }
    }
    let left_box = left.iter().map(Region::bbox).reduce(Aabb2::union);
    let pieces = if keep.is_empty() {
        Vec::new()
    } else {
        intersect(zone, &grow(&keep, r + o)?)?
    };
    Ok(Level {
        pieces,
        crumbs,
        left_edges,
        left,
        left_box,
    })
}
