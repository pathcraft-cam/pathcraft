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

/// Why a strategy offers no link between two consecutive chains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Withheld {
    /// Their ends lie farther apart than the keep-down budget.
    Far,
    /// The straight way between them leaves the operation's boundary.
    Outside,
    /// The cutter loses the part on the way (the surface gives no height there).
    Contact,
    /// The surface on the way lies below both ends (beside a steep wall).
    Below,
    /// The link would descend more than from one waterline level to the next.
    Levels,
    /// The surface's query budget ran out before the pair was tried.
    Untried,
}

impl Withheld {
    fn words(self) -> &'static str {
        match self {
            Withheld::Far => "their ends lie farther apart than the keep-down budget",
            Withheld::Outside => "the way between them leaves the boundary",
            Withheld::Contact => "the cutter leaves the part between them",
            Withheld::Below => "the surface between them lies below both (beside a steep wall)",
            Withheld::Levels => "the link would descend by more than one level",
            Withheld::Untried => "the cutter-location budget ran out before them",
        }
    }
}

/// Diagnostic: the pairs of consecutive cuts a strategy offers no keep-down link for, counted by
/// reason (an info; linking then retracts there).
pub const KEEP_DOWN_WITHHELD: &str = "keep_down_withheld";

/// The info on the pairs in `withheld` (pair index: the chain the link would leave) that `links`
/// does not join after all, `None` when there are none.
pub(crate) fn withheld_note(
    op: &str,
    withheld: &[(usize, Withheld)],
    links: &[Link],
) -> Option<crate::Diagnostic> {
    let linked: std::collections::BTreeSet<usize> = links.iter().map(|l| l.after).collect();
    let mut counts: Vec<(Withheld, usize)> = Vec::new();
    for &(after, why) in withheld {
        if linked.contains(&after) {
            continue;
        }
        match counts.iter_mut().find(|(w, _)| *w == why) {
            Some((_, n)) => *n += 1,
            None => counts.push((why, 1)),
        }
    }
    if counts.is_empty() {
        return None;
    }
    let total: usize = counts.iter().map(|(_, n)| n).sum();
    let parts: Vec<String> = counts
        .iter()
        .map(|(w, n)| format!("{n} where {}", w.words()))
        .collect();
    Some(crate::Diagnostic {
        severity: crate::Severity::Info,
        code: KEEP_DOWN_WITHHELD,
        pointer: format!("{op}/linking/retract"),
        message: format!(
            "keep_down: no link is offered between {total} pairs of consecutive cuts: {}",
            parts.join("; ")
        ),
        at: None,
    })
}

/// The links a strategy offers, the pairs it withholds and why, and whether the surface's query
/// budget ran out before every pair of chains was tried (the rest are withheld as untried).
#[derive(Debug, Default)]
pub(crate) struct Offered {
    pub links: Vec<Link>,
    pub withheld: Vec<(usize, Withheld)>,
    pub exhausted: bool,
}

/// The links between consecutive `chains` that `surf` can trace with samples at most `spacing`
/// apart, for those whose ends lie at most `budget` apart in the plane, whose straight way in
/// the plane `allowed` accepts (the operation's boundary) and that stay above the lower of
/// their ends ([`crate::KEEP_DOWN_BELOW`]). The surface's own query budget running out ends the
/// links there (the chains retract after); its other errors are returned. The surface's slope
/// range (`Surface::contact`) is not consulted: a link crosses what the passes leave out. Its
/// picked faces (`Surface::faces`, M2m.5) are: a link stays where its cutter touches them, as
/// the passes do, and never cuts a face the user left out.
pub(crate) fn offer(
    chains: &[Chain],
    surf: &mut Surface,
    spacing: f64,
    budget: f64,
    allowed: &dyn Fn(pathcraft_geom::Vec2, pathcraft_geom::Vec2) -> bool,
) -> Result<Offered, SurfaceError> {
    let mask = surf.contact.take();
    let out = offer_unmasked(chains, surf, spacing, budget, allowed);
    surf.contact = mask;
    out
}

fn offer_unmasked(
    chains: &[Chain],
    surf: &mut Surface,
    spacing: f64,
    budget: f64,
    allowed: &dyn Fn(pathcraft_geom::Vec2, pathcraft_geom::Vec2) -> bool,
) -> Result<Offered, SurfaceError> {
    let mut out = Offered::default();
    for (after, pair) in chains.windows(2).enumerate() {
        let [chain, next] = pair else { continue };
        if out.exhausted {
            out.withheld.push((after, Withheld::Untried));
            continue;
        }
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
            out.withheld.push((after, Withheld::Far));
            continue;
        }
        if a.xy() != b.xy() && !allowed(a.xy(), b.xy()) {
            out.withheld.push((after, Withheld::Outside));
            continue;
        }
        match along(surf, a, b, spacing) {
            Ok(Ok(points)) => out.links.push(Link {
                after,
                exit,
                points,
            }),
            Ok(Err(why)) => out.withheld.push((after, why)),
            Err(SurfaceError::Budget { .. }) => {
                out.exhausted = true;
                out.withheld.push((after, Withheld::Untried));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// The link from `a` to `b` along the surface (the points after `a`, ending on `b`), or why
/// there is none: the cutter loses contact on the way, or the surface lies more than
/// [`crate::KEEP_DOWN_BELOW`] below the lower end (beside a wall the surface is the floor below
/// it: such a link would plunge into the material the operation has not cut yet).
fn along(
    surf: &mut Surface,
    a: Vec3,
    b: Vec3,
    spacing: f64,
) -> Result<Result<Vec<Vec3>, Withheld>, SurfaceError> {
    if a.xy() == b.xy() {
        return Ok(Ok(vec![b]));
    }
    let t = surf.trace(a.xy(), b.xy(), spacing)?;
    let ([run], true, true) = (t.runs.as_slice(), t.from_start, t.to_end) else {
        return Ok(Err(Withheld::Contact));
    };
    let (Some(&first), Some(&last)) = (run.first(), run.last()) else {
        return Ok(Err(Withheld::Contact));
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
        return Ok(Err(Withheld::Below));
    }
    Ok(Ok(points))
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
            "the keep-down links need more than {} cutter locations: no link along the surface \
             is traced after that point (`keep_down_withheld` counts the pairs of cuts left \
             without a link)",
            super::MAX_DROPS
        ),
        at: None,
    }
}

/// The links between consecutive `chains` of another strategy that cuts `part` (`bvh` is its
/// tree) with the operation of `ctx`: along the drop-cutter surface that drop-cutter finishing
/// with the same tool, allowances and `floor` would ride on, the tool above its flutes included
/// (the module note of [`super`]); with the warnings on what it could not trace. Where that
/// surface cannot be built (a holder of too many sections, a cutter it does not model), no link
/// follows it and a warning says so. Only a cancel is an error. Waterline is its only caller.
pub(crate) fn offer_for(
    ctx: &crate::Context,
    bvh: &pathcraft_mesh::Bvh,
    part: &pathcraft_mesh::Mesh,
    allowance_xy: f64,
    allowance_z: f64,
    floor: f64,
    chains: &[Chain],
) -> Result<(Offered, Vec<crate::Diagnostic>), crate::StrategyError> {
    let op = ctx.op_pointer.as_str();
    match traced_for(ctx, bvh, part, allowance_xy, allowance_z, floor, chains) {
        Ok(o) => {
            let notes = if o.exhausted {
                vec![exhausted_note(op)]
            } else {
                vec![]
            };
            Ok((o, notes))
        }
        Err(e) if e.code == crate::code::CANCELLED => Err(e),
        Err(e) => Ok((
            Offered::default(),
            vec![crate::Diagnostic {
                severity: crate::Severity::Warning,
                code: KEEP_DOWN_UNTRACED,
                pointer: format!("{op}/linking/retract"),
                message: format!(
                    "keep_down: the drop-cutter surface for the links could not be built ({}): \
                     no link follows the surface; levels are linked only across at the upper \
                     level and down to the next, and the other cuts retract fully",
                    e.message
                ),
                at: None,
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
    offer(chains, &mut surf, spacing, budget, &|_, _| true).map_err(surface_err)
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
