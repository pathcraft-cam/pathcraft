//! Keep-down links along the drop-cutter surface (architecture §3, `retract: keep_down`).
//!
//! Source: the link is a pass of drop-cutter finishing between two points (the CL-surface
//! tracing of B. K. Choi, R. B. Jerard, "Sculptured Surface Machining: Theory and
//! Applications", Kluwer 1998, as in [`super::surface`]): its samples lie on the cutter-location
//! surface of the part plus the allowance, and every straight move between them is checked as a
//! pass's is, so a link never cuts a straight chord across a convex surface.
//!
//! A link joins a chain's last cutting point to the next chain's first, at most the keep-down
//! budget apart in the plane ([`crate::keep_down_budget`]); farther chains get none. The trace
//! must keep contact all the way (a link never leaves the surface into the air beside the
//! part, where the surface gives no height). At either end a vertical move joins the chain's
//! point to the surface where their heights differ (a waterline vertex lies a margin outside
//! its own contour, under a cutter grown differently by the allowances): both heights are free
//! cutter locations at that point, and a free cutter location stays free when raised, so the
//! vertical move between them touches nothing. A link replaces the chain's exit, the feed
//! straight up off the surface, which linking then leaves out. Linking decides whether it takes
//! a link (`pathcraft_linking`).

use super::surface::Surface;
use super::surface::SurfaceError;
use crate::Chain;
use crate::Link;
use pathcraft_geom::Vec3;

/// The number of `points`' last points that form an exit: a move straight up off the surface.
pub(crate) fn exit_len(points: &[Vec3]) -> usize {
    match points {
        [.., a, b] if a.x == b.x && a.y == b.y && b.z > a.z => 1,
        _ => 0,
    }
}

/// The links a strategy offers, and whether the surface's query budget ran out before every
/// pair of chains was tried (the rest then retract).
#[derive(Debug, Default)]
pub(crate) struct Offered {
    pub links: Vec<Link>,
    pub exhausted: bool,
}

/// The links between consecutive `chains` that `surf` can trace with samples at most `spacing`
/// apart, for those whose ends lie at most `budget` apart in the plane and that stay above the
/// lower of their ends ([`crate::KEEP_DOWN_BELOW`]). The surface's own query budget running out
/// ends the links there (the chains retract after); its other errors are returned. The
/// surface's mask is not consulted: a link crosses what the passes leave out.
pub(crate) fn offer(
    chains: &[Chain],
    surf: &mut Surface,
    spacing: f64,
    budget: f64,
) -> Result<Offered, SurfaceError> {
    let mask = surf.mask.take();
    let out = offer_unmasked(chains, surf, spacing, budget);
    surf.mask = mask;
    out
}

fn offer_unmasked(
    chains: &[Chain],
    surf: &mut Surface,
    spacing: f64,
    budget: f64,
) -> Result<Offered, SurfaceError> {
    let mut out = Offered::default();
    for (after, pair) in chains.windows(2).enumerate() {
        let [chain, next] = pair else { continue };
        let exit = exit_len(&chain.points);
        let from = chain
            .points
            .len()
            .checked_sub(1 + exit)
            .and_then(|k| chain.points.get(k));
        let (Some(&a), Some(&b)) = (from, next.points.first()) else {
            continue;
        };
        if (b.xy() - a.xy()).length() > budget {
            continue;
        }
        match along(surf, a, b, spacing) {
            Ok(Some(points)) => out.links.push(Link {
                after,
                exit,
                points,
            }),
            Ok(None) => {}
            Err(SurfaceError::Budget { .. }) => {
                out.exhausted = true;
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// The link from `a` to `b` along the surface (the points after `a`, ending on `b`), `None`
/// where the cutter loses contact on the way or the surface lies more than
/// [`crate::KEEP_DOWN_BELOW`] below the lower end (beside a wall the surface is the floor below
/// it: such a link would plunge into the material the operation has not cut yet).
fn along(
    surf: &mut Surface,
    a: Vec3,
    b: Vec3,
    spacing: f64,
) -> Result<Option<Vec<Vec3>>, SurfaceError> {
    if a.xy() == b.xy() {
        return Ok(Some(vec![b]));
    }
    let t = surf.trace(a.xy(), b.xy(), spacing)?;
    let ([run], true, true) = (t.runs.as_slice(), t.from_start, t.to_end) else {
        return Ok(None);
    };
    let (Some(&first), Some(&last)) = (run.first(), run.last()) else {
        return Ok(None);
    };
    let mut points = Vec::with_capacity(run.len() + 2);
    if first.z != a.z {
        points.push(Vec3::new(a.x, a.y, first.z));
    }
    points.extend(
        run.get(1..run.len().saturating_sub(1))
            .unwrap_or(&[])
            .iter()
            .copied(),
    );
    if last.z != b.z {
        points.push(Vec3::new(b.x, b.y, last.z));
    }
    points.push(b);
    let lowest = a.z.min(b.z) - crate::KEEP_DOWN_BELOW;
    if points.iter().any(|q| q.z < lowest) {
        return Ok(None);
    }
    Ok(Some(points))
}

/// Diagnostic: the keep-down links could not all be traced (a warning): the surface's query
/// budget ran out, or the surface could not be built for the tool; those chains retract.
pub const KEEP_DOWN_UNTRACED: &str = "keep_down_untraced";

/// The info or warning for links the surface's query budget left untried.
pub(crate) fn exhausted_note(op: &str) -> crate::Diagnostic {
    crate::Diagnostic {
        severity: crate::Severity::Warning,
        code: KEEP_DOWN_UNTRACED,
        pointer: format!("{op}/linking/retract"),
        message: format!(
            "the keep-down links need more than {} cutter locations: the cuts after the last \
             link traced retract fully",
            super::MAX_DROPS
        ),
    }
}

/// The links between consecutive `chains` of another strategy that cuts `part` (`bvh` is its
/// tree) with the operation of `ctx`: along the drop-cutter surface that drop-cutter finishing
/// with the same tool, allowances and `floor` would ride on, the tool above its flutes included
/// (the module note of [`super`]). Where that surface cannot be built or traced (a holder of too
/// many sections, a cutter it does not model), there are no links and a warning says so: the
/// chains retract as without keep-down. Only a cancel is an error.
pub(crate) fn offer_for(
    ctx: &crate::Context,
    bvh: &pathcraft_mesh::Bvh,
    part: &pathcraft_mesh::Mesh,
    allowance_xy: f64,
    allowance_z: f64,
    floor: f64,
    chains: &[Chain],
) -> Result<(Vec<Link>, Vec<crate::Diagnostic>), crate::StrategyError> {
    let op = ctx.op_pointer.as_str();
    match traced_for(ctx, bvh, part, allowance_xy, allowance_z, floor, chains) {
        Ok(o) => {
            let notes = if o.exhausted {
                vec![exhausted_note(op)]
            } else {
                vec![]
            };
            Ok((o.links, notes))
        }
        Err(e) if e.code == crate::code::CANCELLED => Err(e),
        Err(e) => Ok((
            vec![],
            vec![crate::Diagnostic {
                severity: crate::Severity::Warning,
                code: KEEP_DOWN_UNTRACED,
                pointer: format!("{op}/linking/retract"),
                message: format!(
                    "keep_down: the drop-cutter surface for the links could not be built ({}): \
                     the tool retracts fully between the cuts",
                    e.message
                ),
            }],
        )),
    }
}

fn traced_for(
    ctx: &crate::Context,
    bvh: &pathcraft_mesh::Bvh,
    part: &pathcraft_mesh::Mesh,
    allowance_xy: f64,
    allowance_z: f64,
    floor: f64,
    chains: &[Chain],
) -> Result<Offered, crate::StrategyError> {
    use super::body;
    use crate::StrategyError;
    use crate::code;
    let op = ctx.op_pointer.as_str();
    let tool = &ctx.tool;
    let surface_err = |e: SurfaceError| match e {
        SurfaceError::Drop(e) => StrategyError::new(e.code(), format!("{op}/tool"), e.to_string()),
        SurfaceError::Budget { limit } => StrategyError::new(
            code::TOO_LARGE,
            format!("{op}/linking/retract"),
            format!("the keep-down links need more than {limit} cutter locations"),
        ),
    };
    let pieces = body::pieces(tool)
        .map_err(|msg| StrategyError::new(code::TOO_LARGE, format!("{op}/tool/holder"), msg))?;
    let grid = body::HeightGrid::new(part);
    let lowest = pieces
        .iter()
        .map(|p| p.offset)
        .fold(f64::INFINITY, f64::min);
    let narrowest = pieces
        .iter()
        .map(|p| p.cutter.diameter() / 2.0)
        .fold(f64::INFINITY, f64::min);
    let axis = crate::fixed_axis(&ctx.tool_axis, op)?;
    let material = if ctx.stock.max.z + super::surface::BODY_CLEARANCE > floor + lowest {
        Some(body::material(ctx, axis, narrowest)?)
    } else {
        None
    };
    let mut surf = Surface::new(
        bvh,
        tool.effective_cutter(),
        allowance_xy,
        allowance_z,
        floor,
        super::MAX_DROPS,
    )
    .and_then(|s| s.with_body(&pieces, allowance_xy, &grid, material.as_ref()))
    .map_err(surface_err)?;
    let spacing = super::sample_spacing(surf.grown(), surf.smallest_radius());
    let budget = crate::keep_down_budget(tool.effective_diameter());
    offer(chains, &mut surf, spacing, budget).map_err(surface_err)
}

#[cfg(test)]
mod tests {
    use super::exit_len;
    use pathcraft_geom::Vec3;

    #[test]
    fn an_exit_is_a_last_move_straight_up() {
        let p = |x, z| Vec3::new(x, 0.0, z);
        assert_eq!(exit_len(&[p(0.0, 1.0), p(1.0, 1.0), p(1.0, 5.0)]), 1);
        assert_eq!(exit_len(&[p(0.0, 1.0), p(1.0, 1.0)]), 0);
        assert_eq!(exit_len(&[p(0.0, 1.0), p(0.0, 0.5)]), 0);
        assert_eq!(exit_len(&[p(0.0, 1.0)]), 0);
        assert_eq!(exit_len(&[]), 0);
    }
}
