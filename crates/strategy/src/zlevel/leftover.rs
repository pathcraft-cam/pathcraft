//! Z-level rest roughing: each level cleared only where the earlier operations left material.
//!
//! Source: the machining region of a Z-level rough (B. K. Choi, R. B. Jerard, "Sculptured
//! Surface Machining", Kluwer 1998, the chapter on rough cutting) intersected with the section
//! of a Z-map stock model (the same book, the chapter on cutting simulation), the leftover
//! grown by the tool's reach as a Minkowski sum (J. Serra, "Image Analysis and Mathematical
//! Morphology", Academic Press 1982, ch. II); see [`crate::rest3d`].
//!
//! At a level with its tip at z the material left there is L, the section of the in-process
//! material at z (it holds the true section). The tool, of radius r, cuts some of L from every
//! centre within r of it. Z-level allows centres in `face ⊖ base` (`base` = r + allowance +
//! wall margin, `face` the level's material). So the region a rest level pockets is
//!
//! ```text
//! R = (L ⊕ (r − REACH_MARGIN + base)) ∩ face,   whose zone R ⊖ base ⊇ (L ⊕ (r − REACH_MARGIN)) ∩ (face ⊖ base)
//! ```
//!
//! (erosion distributes over the intersection, and `(L ⊕ (a + b)) ⊖ b ⊇ L ⊕ a`): every tool
//! position that would cut more than [`REACH_MARGIN`](crate::rest3d::REACH_MARGIN) of the leftover
//! radially is a position the pocket may use, and the pocket's rings reach the leftover's edge
//! from outside it. What the tool would cut less deep is left: the views' own tolerance and the
//! allowance bands along walls the earlier operation finished stay uncut, instead of a pass
//! tracing every wall. Material above z stands only where L is (every cut along +Z removes
//! everything above the cutter), so levels above already took what they could reach.
//!
//! **Another index position's cuts** (D174, `material::carried`) can leave material above a
//! gap: a slab on this side over what the other side cleared. There L is the material between
//! this level and the one above it (`InProcess::regions_between`), not everything at or above
//! z: the slab is the upper levels' to take, and the gap under it is not cut again. This is
//! safe for the tool: Z-level never cuts under an overhang, so the centres a level allows
//! lie within those of every level above it, and material an upper level could not reach is
//! out of reach here too; every chain still enters as into material, from above the
//! heightfield's bound. The radial margin is then at least the carried model's skin
//! (`Rest::reach_margin`): that much of the model stands proud of a wall the other position
//! cut and is not there to be machined. In height nothing is left out: a film between the
//! two sides' floors is cut.
//!
//! The section is the costly view, and many rest levels lie between two levels of the earlier
//! rough. Where every earlier cut was made with a flat end mill (its section at any height
//! above its tip is its full radius) and no earlier move has its tip between two heights (each
//! lies wholly at or below the lower, or wholly above the upper), the section at both heights
//! is computed from the same pieces with the same radii, so the leftover of the upper is
//! reused as it is ([`same_section`]): an exact reuse, not an approximation.

use crate::rest3d::Rest;
use crate::rest3d::SECTION_TOL;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::difference;
use pathcraft_geom::offset_loops;
use pathcraft_geom::regions_from_loops;
use pathcraft_tool::Cutter;

/// The material the earlier operations left at height `z`, and that grown by the tool's reach
/// (`radius − REACH_MARGIN`) and by `base`: the area a rest level may clear (still to be cut down to
/// each face). Empty when nothing is left.
pub(super) struct Leftover {
    pub left: Vec<Region>,
    pub grown: Vec<Region>,
}

/// Why a rest level could not be computed: the material's error, or the geometry's.
pub(super) enum LeftoverError {
    Material(crate::StrategyError),
    Geom(GeomError),
}

pub(super) fn leftover(
    rest: &Rest<'_>,
    axis: UnitVec3,
    z: f64,
    above: Option<f64>,
    radius: f64,
    base: f64,
) -> Result<Leftover, LeftoverError> {
    // Of what another index position left (D174), the columns with material between this
    // level and the one above it: what stands higher was the upper levels' (the module note).
    let left = rest
        .material
        .regions_between(axis, z, above, SECTION_TOL)
        .map_err(LeftoverError::Material)?;
    if left.is_empty() {
        return Ok(Leftover {
            left,
            grown: Vec::new(),
        });
    }
    let grow = (radius - rest.reach_margin()).max(0.0) + base;
    // Every boundary offset together, so that grown pieces that meet merge.
    let boundaries: Vec<Polyline> = left
        .iter()
        .flat_map(|r| std::iter::once(r.outer().clone()).chain(r.holes().iter().cloned()))
        .collect();
    // Every boundary has its region on the left; growing moves them to the right.
    let loops =
        offset_loops(&boundaries, -grow, OffsetLimits::default()).map_err(LeftoverError::Geom)?;
    let grown = regions_from_loops(&loops).map_err(LeftoverError::Geom)?;
    Ok(Leftover { left, grown })
}

/// The part of `face` inside `grown`: `face − (face − grown)`.
pub(super) fn within(face: &Region, grown: &[Region]) -> Result<Vec<Region>, GeomError> {
    if grown.is_empty() {
        return Ok(Vec::new());
    }
    let face = std::slice::from_ref(face);
    let outside = difference(face, grown, OffsetLimits::default())?;
    if outside.is_empty() {
        return Ok(face.to_vec());
    }
    difference(face, &outside, OffsetLimits::default())
}

/// Whether the material's section at `lower` is the one at `upper` (> `lower`, both within the
/// stock's heights): every earlier cut was made with a flat end mill, and every earlier move lies
/// wholly at or below `lower` or wholly above `upper`.
pub(super) fn same_section(rest: &Rest<'_>, lower: f64, upper: f64) -> bool {
    let stock = rest.material.stock();
    let inside = |z: f64| z >= stock.min.z && z <= stock.max.z;
    if !(lower < upper && inside(lower) && inside(upper)) {
        return false;
    }
    // What other index positions cut (D174) has no tip heights to compare: read every level.
    if rest.material.carried().is_some() {
        return false;
    }
    rest.material.cuts().iter().all(|cut| {
        matches!(cut.tool.effective_cutter(), Cutter::Flat { .. })
            && cut.toolpath.chains.iter().all(|chain| {
                let apart = |lo: f64, hi: f64| hi <= lower || lo > upper;
                match chain.points.as_slice() {
                    [only] => apart(only.z, only.z),
                    pts => pts
                        .windows(2)
                        .all(|w| apart(w[0].z.min(w[1].z), w[0].z.max(w[1].z))),
                }
            })
    })
}
