//! Offset rings grown from the part: a level whose zone holds the part's keep-out (the zone's
//! holes) is cleared with rings at whole stepovers from that keep-out, grown outwards and clipped
//! to the zone, instead of rings shrunk from the stock's outline inwards. Rings shrunk from the
//! outline meet round the part in corners and leave small loops there (corpus 18, 20); rings
//! grown from the part follow its shape and end on the stock's edge.
//!
//! Source: contour-parallel offsetting (M. Held, "On the Computational Geometry of Pocket
//! Machining", LNCS 500, Springer 1991, ch. 1–2) with the offsets taken from the islands instead
//! of the outer boundary: ring k is the boundary of the keep-out grown by k stepovers
//! (`geom::offset_regions`). Every point of the zone lies within half a stepover of the ring whose
//! distance is nearest its own distance from the keep-out (the distance changes continuously
//! along the way to the nearest keep-out point), or, where that ring is clipped away, near the
//! zone's outer boundary, whose own ring is cut first. The rings are clipped where they cross the
//! zone's edges: their linearisations are cut at the crossings and each stretch whose middle lies
//! in the zone is kept on the exact curve (`track::Traced::stretch`).
//!
//! The passes run from the outside in: the zone's outer boundary, then the rings from the
//! outermost to the keep-out's own (the finishing pass round the part). Climb cutting runs each
//! ring against its boundary's direction, so the material still standing (towards the part) lies
//! on the tool's right.

use crate::pocket::Clearing;
use crate::track::Traced;
use crate::track::Track;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;

/// Why the rings could not be grown.
#[derive(Debug)]
pub(super) enum GrownError {
    Geom(String),
    TooLarge(String),
    Cancelled,
}

/// A boundary of a grown keep-out traced in the cutting direction, avoiding the keep-out.
fn traced(b: &Polyline, conventional: bool, budget: &mut usize) -> Result<Traced, GrownError> {
    // The grown keep-out lies on the left of its boundaries; climb runs them backwards.
    let (pl, avoid) = if conventional {
        (b.clone(), Side::Left)
    } else {
        (b.reversed(), Side::Right)
    };
    Traced::new(&pl, Some(avoid), false, budget).map_err(GrownError::TooLarge)
}

/// Where the segments `a`–`b` and `c`–`d` cross properly, as the share of `a`–`b`.
fn crossing(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<f64> {
    let r = b - a;
    let s = d - c;
    let den = r.cross(s);
    if den.abs() <= 1e-12 * r.length() * s.length() {
        return None;
    }
    let t = (c - a).cross(s) / den;
    let u = (c - a).cross(r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// The stretches of `ring` inside `zone` (whose edges are `edges`), in the ring's order: the
/// whole ring where it never crosses an edge and lies inside.
fn clipped(ring: &Traced, zone: &Region, edges: &[(Vec2, Vec2)]) -> Vec<Track> {
    let total = ring.length();
    if total <= 0.0 {
        return Vec::new();
    }
    let mut at: Vec<f64> = Vec::new();
    for (i, w) in ring.lin.windows(2).enumerate() {
        let (Some(&a), Some(&b), Some(&c0)) = (w.first(), w.get(1), ring.cum.get(i)) else {
            continue;
        };
        let len = (b - a).length();
        for &(c, d) in edges {
            if let Some(t) = crossing(a, b, c, d) {
                at.push(c0 + t * len);
            }
        }
    }
    let inside = |s0: f64, s1: f64| zone.contains(ring.locate((s0 + s1) * 0.5).p);
    if at.is_empty() {
        return if inside(0.0, total) {
            vec![ring.whole()]
        } else {
            Vec::new()
        };
    }
    at.sort_by(f64::total_cmp);
    at.dedup_by(|x, y| (*x - *y).abs() <= 1e-9);
    let mut out = Vec::new();
    // Between consecutive crossings, and from the last round to the first.
    for w in at.windows(2) {
        let (Some(&s0), Some(&s1)) = (w.first(), w.get(1)) else {
            continue;
        };
        if s1 - s0 > 1e-9 && inside(s0, s1) {
            out.push(ring.stretch(ring.locate(s0), ring.locate(s1)));
        }
    }
    if let (Some(&first), Some(&last)) = (at.first(), at.last()) {
        let s1 = first + total;
        if s1 - last > 1e-9 && inside(last, s1) {
            let to = ring.locate(s1);
            out.push(ring.stretch(ring.locate(last), to));
        }
    }
    out
}

/// The passes of a level grown from the part (module note), or `None` where some piece of the
/// zone holds no keep-out to grow from (it is cleared as before).
pub(super) fn rings(
    zone: &[Region],
    c: &Clearing,
    budget: &mut usize,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Option<Vec<Track>>, GrownError> {
    if zone.is_empty() || zone.iter().any(|z| z.holes().is_empty()) {
        return Ok(None);
    }
    let geo = |e: pathcraft_geom::GeomError| GrownError::Geom(e.to_string());
    let conventional = c.reverse;
    let mut out = Vec::new();
    for z in zone {
        // The zone's outer boundary first, in the pocket's own direction.
        let outer = crate::pocket::boundary_ring(z.outer(), c.reverse, budget)
            .map_err(GrownError::TooLarge)?;
        let mut edges: Vec<(Vec2, Vec2)> = outer.edges().collect();
        let mut holes = Vec::new();
        for h in z.holes() {
            let t =
                crate::pocket::boundary_ring(h, c.reverse, budget).map_err(GrownError::TooLarge)?;
            edges.extend(t.edges());
            holes.push(Region::new(h.clone(), Vec::new()).map_err(geo)?);
        }
        out.push(outer.whole());
        // Rings at 1, 2, … stepovers out until none reaches into the zone; then the keep-out's
        // own boundaries.
        let mut grown: Vec<Vec<Track>> = Vec::new();
        for k in 1.. {
            cancel.check().map_err(|_| GrownError::Cancelled)?;
            if k > crate::pocket::MAX_RINGS {
                return Err(GrownError::TooLarge(format!(
                    "more than {} rings",
                    crate::pocket::MAX_RINGS
                )));
            }
            let g =
                pathcraft_geom::offset_regions(&holes, c.over * k as f64, OffsetLimits::default())
                    .map_err(geo)?;
            let mut pieces = Vec::new();
            for r in &g {
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    let t = traced(b, conventional, budget)?;
                    pieces.extend(clipped(&t, z, &edges));
                }
            }
            if pieces.is_empty() {
                break;
            }
            grown.push(pieces);
        }
        out.extend(grown.into_iter().rev().flatten());
        // The finishing pass round the part: the zone's holes, as the pocket runs them.
        for h in z.holes() {
            let t =
                crate::pocket::boundary_ring(h, c.reverse, budget).map_err(GrownError::TooLarge)?;
            out.push(t.whole());
        }
    }
    Ok(Some(out))
}
