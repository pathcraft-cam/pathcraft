//! The passes of adaptive clearing: contour-parallel offsets of a region with their corners
//! rounded.
//!
//! Source: V. Pateloup, E. Duc, P. Ray, "Corner optimization for pocket machining",
//! International Journal of Machine Tools and Manufacture 44 (2004) 1343–1353: the corners of a
//! contour-parallel pocketing path are given larger radii, so that the path is tangent-continuous
//! and the machine keeps its feed, while the radial depth of cut along the path is checked. The
//! offsets themselves are those of offset pocketing (M. Held, "On the Computational Geometry of
//! Pocket Machining", LNCS 500, Springer 1991, ch. 1–2), and a corner is rounded with radius ρ
//! by a morphological opening (J. Serra, "Image Analysis and Mathematical Morphology", Academic
//! Press 1982, ch. II): the pass at depth D is the boundary of (region ⊖ (D + ρ)) ⊕ ρ, computed
//! with two offsets (`geom::Region::offset`).
//!
//! **What the rounding guarantees.** The opened set lies inside region ⊖ D, so a rounded pass
//! never leaves the area the tool centre may be in at that depth, and its boundary has no corner
//! tighter than ρ towards the inside: the erosion of a region has only corners that turn
//! towards its inside, and the opening replaces each by an arc of radius ρ tangent to both
//! sides. Lines and arcs are what the IR and the controllers write, so the passes are
//! tangent-continuous with a curvature of at most 1/ρ on the rounded corners; they are not
//! curvature-continuous (the paper's B-spline variant is not built).
//!
//! **Radii.** Pass 0, along the walls, is rounded with the corner radius, a small one: a sharp
//! corner of a tool path cannot be cut within an engagement target at all (arriving in a corner
//! of interior angle 2β, the tool's edge meets the material it leaves there over 180° − 2β,
//! however little is left), so the walls' corners keep that radius and what a tool of the same
//! diameter would still reach beyond it is reported. Every pass further in is rounded with the
//! smoothing radius, at most the tool radius. Two neighbouring passes leave no rib between their
//! corners while s + ρ(1 − sin β) ≤ R(1 + sin β), s the distance between passes (the tool on
//! the outer pass's legs reaches R / sin β from its corner along the bisector, the tool on the
//! inner pass's arc to within (s + ρ(1 − sin β)) / sin β − R of it): for ρ up to R − s at any
//! angle, for ρ = R and s = 0.4 R down to corners of 23°. A rib in a sharper corner is material
//! like any other to the walk of the passes outside it, and is reported if it stays. Where a
//! part of the region is too narrow for the smoothing radius at a
//! depth but not for the corner radius, it gets a pass with the corner radius there, so no part
//! a tighter pass would enter is skipped; such a pass is marked with the pass around it
//! (`Passes::under`), after which it is cut. The radial depth of cut the rounding adds in the
//! corners is not bounded here: the walk measures the engagement along every pass and loops
//! where it would pass the target (`walk`).

use super::Fail;
use super::MAX_RINGS;
use super::path::Route;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;

/// How the passes of a region are laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Layout {
    /// How far (mm) pass 0 keeps the tool centre inside the region.
    pub base: f64,
    /// The distance between passes (mm).
    pub over: f64,
    /// The corner radius of pass 0 and of the inner passes (mm).
    pub wall_radius: f64,
    pub inner_radius: f64,
    /// Passes run against the boundaries' own direction (conventional cutting).
    pub reverse: bool,
}

/// `region` shrunk by `depth` and opened by `rho`: each piece of region ⊖ (depth + rho) with a
/// point inside it and its dilation by `rho`.
fn opened(region: &Region, depth: f64, rho: f64) -> Result<Vec<(Vec2, Vec<Region>)>, GeomError> {
    let limits = OffsetLimits::default();
    let mut out = Vec::new();
    for core in region.offset(-(depth + rho), limits)? {
        let probe = core.outer().vertices().first().map(|v| v.p);
        let grown = core.offset(rho, limits)?;
        if let Some(probe) = probe {
            out.push((probe, grown));
        }
    }
    Ok(out)
}

/// The passes of a region.
#[derive(Debug, Clone, Default)]
pub(super) struct Passes {
    /// For each depth k (0 along the walls, then every `over` further in, until nothing is
    /// left), the closed curves of that depth, each in its direction of travel.
    pub rings: Vec<Vec<Route>>,
    /// For each curve, `None` when it is rounded with its depth's radius. A curve of a part too
    /// narrow for that (rounded with the corner radius) has the depth of the nearest pass around
    /// it that is rounded with its depth's radius: it is cut after that pass, whose trochoid
    /// may leave it nothing to cut (`walk`).
    pub under: Vec<Vec<Option<usize>>>,
    /// The regions the pass along the walls bounds.
    pub walls: Vec<Region>,
}

/// The passes of `region`.
pub(super) fn passes(region: &Region, layout: &Layout, cancel: &Cancel) -> Result<Passes, Fail> {
    let mut out = Passes::default();
    // The regions of the depth before, each with the depth its curves are cut after (its own
    // when it is rounded with its depth's radius).
    let mut before: Vec<(Region, usize)> = Vec::new();
    loop {
        cancel.check().map_err(|_| Fail::Cancelled)?;
        let k = out.rings.len();
        if k > MAX_RINGS {
            return Err(Fail::TooLarge(format!("more than {MAX_RINGS} passes")));
        }
        let depth = layout.base + layout.over * k as f64;
        let rho = if k == 0 {
            layout.wall_radius
        } else {
            layout.inner_radius
        };
        let wide = opened(region, depth, rho)?;
        let mut regions: Vec<(Region, usize)> = wide
            .iter()
            .flat_map(|(_, g)| g.iter().map(|g| (g.clone(), k)))
            .collect();
        if rho > layout.wall_radius {
            // Parts too narrow for the smoothing radius here, but not for the corner radius.
            for (probe, grown) in opened(region, depth, layout.wall_radius)? {
                // The pass of the depth before this part lies in, or the one that pass is cut
                // after.
                let root = before
                    .iter()
                    .find(|(g, _)| g.contains(probe))
                    .map_or(k.saturating_sub(1), |&(_, root)| root);
                for g in grown {
                    if !wide.iter().any(|(probe, _)| g.contains(*probe)) {
                        regions.push((g, root));
                    }
                }
            }
        }
        if regions.is_empty() {
            return Ok(out);
        }
        if k == 0 {
            out.walls = regions.iter().map(|(g, _)| g.clone()).collect();
        }
        let mut rings = Vec::new();
        let mut under = Vec::new();
        for (g, root) in &regions {
            for b in std::iter::once(g.outer()).chain(g.holes()) {
                let route = Route::of(b, layout.reverse);
                if !route.is_empty() {
                    rings.push(route);
                    under.push((*root != k).then_some(*root));
                }
            }
        }
        out.rings.push(rings);
        out.under.push(under);
        before = regions;
    }
}
