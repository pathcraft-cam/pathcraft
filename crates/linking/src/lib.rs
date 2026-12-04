//! Leads, ramps, retracts and ordering (architecture §2).
//!
//! Chains are linked with the strict rapid policy of architecture §3: every rapid moves only
//! along the tool axis or only across it at `safe_z`, and a rapid descent stops `RAPID_STANDOFF`
//! above the remaining material; the rest of the way down is a plunge, a ramp or a helix. Between
//! chains the tool retracts fully to `safe_z`; `minimum` returns `unsupported`.
//!
//! **Keep-down links** (`retract: keep_down`, architecture §3). A strategy that cuts along a
//! surface offers a link from a chain to the next one ([`pathcraft_strategy::Link`]): feed moves
//! along that surface, never a straight chord across it (drop-cutter and waterline follow the
//! drop-cutter surface of the part plus its allowance, `pathcraft_strategy::dropcutter`). Linking
//! takes the link in place of the chain's exit, the retract, the rapids and the next chain's
//! entry when all of these hold, and retracts fully otherwise:
//!
//! * the chains keep their order (`reorder` off), neither has a lead nor the first a dwell;
//! * its ends lie at most [`keep_down_budget`] apart in the plane: [`KEEP_DOWN_DIAMETERS`] tool
//!   diameters, so a link crosses a band the operation leaves out (a slope range) or joins two
//!   waterline levels, but never runs across the part where a retract and a rapid are the
//!   shorter way;
//! * no move of it descends more steeply than the tool may ramp (its `max_ramp_angle`, 90° for
//!   a centre-cutting tool): a link may run through material the operation has not cut yet.
//!
//! A link's moves are `Link` feed moves at the operation's cut feed (within the machine's limits
//! like every feed, [`limit_feeds`]); the oracle judges them like any cut.
//! The arcs of a chain, lead arcs and helix turns are IR arcs, which the post writes as G2/G3
//! (architecture §6); a ramp along an arc of the chain is a helix about the arc's centre.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod entry;
pub mod feed;
pub mod order;

use pathcraft_geom::Pose;
use pathcraft_geom::Side;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use pathcraft_job::Entry;
use pathcraft_job::Feeds;
use pathcraft_job::Lead;
use pathcraft_job::Linking;
use pathcraft_job::Retract;
use pathcraft_strategy::Bend;
use pathcraft_strategy::Chain;
use pathcraft_strategy::Link;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::Toolpath;
use pathcraft_strategy::code;

pub use feed::FeedLimits;
pub use feed::Limited;
pub use feed::limit_feeds;

/// A rapid descent stops this far above the remaining material (oracle.md §3, rapid clearance).
pub const RAPID_STANDOFF: f64 = 1.0;

/// A keep-down link's ends lie at most this many tool diameters apart in the plane.
pub const KEEP_DOWN_DIAMETERS: f64 = pathcraft_strategy::KEEP_DOWN_DIAMETERS;

/// The longest keep-down link (mm, between its ends in the plane) for a tool of `radius`.
pub fn keep_down_budget(radius: f64) -> f64 {
    pathcraft_strategy::keep_down_budget(2.0 * radius)
}

/// What linking needs besides the toolpath.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkParams {
    /// JSON pointer of the operation (for errors).
    pub op_pointer: String,
    /// JSON pointer of the setup (for clearance errors).
    pub setup_pointer: String,
    pub safe_z: f64,
    pub feeds: Feeds,
    pub linking: Linking,
    /// The tool's steepest ramp into material, degrees (90: it can plunge).
    pub ramp_limit: f64,
    /// The tool's effective radius (mm).
    pub tool_radius: f64,
}

/// The linked moves and the pose they end at (on `safe_z`).
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    pub items: Vec<Item>,
    pub end: Pose,
}

fn mv(kind: MoveKind, p: Vec3) -> Item {
    shaped(kind, Shape::Line, p)
}

fn shaped(kind: MoveKind, shape: Shape, p: Vec3) -> Item {
    Item::Move(Move {
        kind,
        shape,
        to: Pose::new(p, UnitVec3::Z),
        hint: vec![],
    })
}

/// An arc about `centre` in the plane of the move, counter-clockwise about +Z when `ccw`.
fn arc(centre: Vec2, z: f64, ccw: bool) -> Shape {
    Shape::Arc {
        center: Vec3::new(centre.x, centre.y, z),
        normal: UnitVec3::Z,
        ccw,
        turns: 0,
    }
}

/// Links `toolpath` starting from `from`, which must be on the tool axis +Z.
pub fn link(toolpath: &Toolpath, p: &LinkParams, from: Pose) -> Result<Linked, StrategyError> {
    let op = p.op_pointer.as_str();
    let unsupported = |field: &str, what: &str| {
        Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/linking/{field}"),
            format!("{what} is not implemented yet (roadmap M1)"),
        ))
    };
    let entry_at = |field: &str| format!("{op}/linking/entry{field}");
    match p.linking.entry {
        Entry::Plunge => {}
        Entry::Ramp { angle } | Entry::Helix { angle, .. } if angle > p.ramp_limit => {
            let which = if matches!(p.linking.entry, Entry::Ramp { .. }) {
                "ramp"
            } else {
                "helix"
            };
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                entry_at(&format!("/{which}/angle")),
                format!(
                    "{angle}° is steeper than this tool can ramp ({}°)",
                    p.ramp_limit
                ),
            ));
        }
        Entry::Ramp { .. } => {}
        Entry::Helix { r, .. } => {
            // A helix no wider than the tool leaves no core standing in its middle.
            if r >= p.tool_radius {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    entry_at("/helix/r"),
                    format!(
                        "a helix of radius {r} mm would leave a core; it must be below the tool radius {}",
                        p.tool_radius
                    ),
                ));
            }
        }
    }
    match p.linking.retract {
        Retract::Full => {}
        Retract::Minimum => return unsupported("retract", "minimum retract"),
        Retract::KeepDown => {}
    }
    for (axis, at) in [
        (toolpath.axis, "the toolpath"),
        (from.axis, "the start pose"),
    ] {
        if !axis.approx_eq(UnitVec3::Z, 0.0) {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{op}/tool_axis"),
                format!(
                    "{at} has tool axis {}; this build links +Z only",
                    axis.get()
                ),
            ));
        }
    }

    let safe = p.safe_z;
    let rapid = |q: Vec3| mv(MoveKind::Rapid, q);
    let plunge = MoveKind::Feed {
        f: p.feeds.plunge,
        class: FeedClass::Plunge,
    };
    let cut = MoveKind::Feed {
        f: p.feeds.cut,
        class: FeedClass::Cut,
    };
    let ramp = MoveKind::Feed {
        f: p.feeds.ramp.unwrap_or(p.feeds.plunge),
        class: FeedClass::Ramp,
    };

    let mut items = Vec::new();
    let mut at = from.p;
    let lead_feed = MoveKind::Feed {
        f: p.feeds.lead.unwrap_or(p.feeds.cut),
        class: FeedClass::LeadIn,
    };
    let chains = ordered(toolpath, from.p);
    // The link taken after each chain, in linking order (keep-down only).
    let taken = taken_links(toolpath, &chains, p);
    // Whether the chain being linked was reached by a keep-down link (it is then entered there).
    let mut linked_in = false;
    for (i, &chain) in chains.iter().enumerate() {
        let link_out = taken.get(i).and_then(|l| l.as_ref());
        if !chain.bends_fit() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!(
                    "a chain of {} points has {} bends (one per move expected)",
                    chain.points.len(),
                    chain.bends.len()
                ),
            ));
        }
        if !chain.power_fits() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!(
                    "a chain of {} points has {} beam powers (none, or one from 0 to 1 per move \
                     expected)",
                    chain.points.len(),
                    chain.power.len()
                ),
            ));
        }
        // Entries, leads and plunges are a cutter's; a beam's links are not written yet, and
        // its power is never dropped to link it as a cutter's chain (AGENTS.md rule 2).
        if chain.is_laser() {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                op,
                "linking a laser's chains (moves with a beam power) is not implemented yet \
                 (roadmap M5.13)",
            ));
        }
        if !chain.feed_scale_fits() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!(
                    "a chain of {} points has {} feed scales (none, or one finite positive factor \
                     per move expected)",
                    chain.points.len(),
                    chain.feed_scale.len()
                ),
            ));
        }
        // The chain with its leads: lead-in arc, the cut, lead-out arc.
        let (lead_in, lead_out) = leads(chain, toolpath.axis, &p.linking, op)?;
        let n_in = lead_in.points.len();
        let n_cut = chain.points.len();
        let mut path: Vec<Vec3> = lead_in.points;
        path.extend(chain.points.iter().copied());
        let n_out = lead_out.points.len();
        path.extend(lead_out.points);
        // The shape of the move that ends at each point: the lead-in arc ends on the cut's
        // first point, the lead-out arc on its own end.
        let mut shapes: Vec<Shape> = vec![Shape::Line; path.len()];
        // The chain's own moves: move k ends on its point k + 1.
        for k in 0..n_cut.saturating_sub(1) {
            if let Bend::Arc { center, ccw } = chain.bend(k)
                && let Some(s) = shapes.get_mut(n_in + k + 1)
            {
                *s = Shape::Arc {
                    center,
                    normal: toolpath.axis,
                    ccw,
                    turns: 0,
                };
            }
        }
        if n_in > 0
            && let Some(s) = shapes.get_mut(n_in)
        {
            *s = lead_in.shape;
        }
        if n_out > 0
            && let Some(s) = shapes.last_mut()
        {
            *s = lead_out.shape;
        }
        // The kind of the move that ends at point k: the move onto the cut's first point is
        // still the lead-in. The chain's move j (ending at point n_in + j + 1) runs at the cut
        // feed times its scale.
        let kind_of = |k: usize| {
            if n_in > 0 && k <= n_in {
                lead_feed
            } else if k < n_in + n_cut {
                let j = k.saturating_sub(n_in + 1);
                MoveKind::Feed {
                    f: p.feeds.cut * chain.feed_scale(j),
                    class: FeedClass::Cut,
                }
            } else {
                MoveKind::Feed {
                    f: p.feeds.lead.unwrap_or(p.feeds.cut),
                    class: FeedClass::LeadOut,
                }
            }
        };
        let Some((&start, rest)) = path.split_first() else {
            continue;
        };
        let floor = chain.material_top + RAPID_STANDOFF;
        if floor > safe {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/clearance/plane/safe_z", p.setup_pointer),
                format!(
                    "safe_z {safe} is less than {RAPID_STANDOFF} mm above the material at {}",
                    chain.material_top
                ),
            ));
        }
        // Up along the axis, across at safe_z, down along the axis: never two at once.
        if linked_in {
            // The link ended on the chain's first point.
        } else if at.z != safe {
            at = Vec3::new(at.x, at.y, safe);
            items.push(rapid(at));
        }
        if !linked_in && (at.x, at.y) != (start.x, start.y) {
            at = Vec3::new(start.x, start.y, safe);
            items.push(rapid(at));
        }
        let stop = start.z.max(floor);
        if !linked_in && stop < at.z {
            at = Vec3::new(start.x, start.y, stop);
            items.push(rapid(at));
        }
        if !linked_in && start.z < at.z {
            let pts = &path;
            match p.linking.entry {
                // A single point (a drilled hole) is always a plunge.
                _ if pts.len() < 2 || !chain.enters_material => {
                    if chain.enters_material && p.ramp_limit < 90.0 {
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            entry_at(""),
                            "this tool cannot plunge into material (it does not cut at its centre)",
                        ));
                    }
                    items.push(mv(plunge, start));
                }
                Entry::Plunge => {
                    if p.ramp_limit < 90.0 {
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            entry_at(""),
                            "this tool cannot plunge into material (it does not cut at its centre); use a ramp or helix entry",
                        ));
                    }
                    items.push(mv(plunge, start));
                }
                Entry::Ramp { angle } => {
                    let (down, back) = entry::ramp(pts, &shapes, at.z, angle).map_err(|m| {
                        StrategyError::new(code::INVALID_VALUE, entry_at("/ramp/angle"), m)
                    })?;
                    items.extend(down.into_iter().map(|(q, s)| shaped(ramp, s, q)));
                    items.extend(back.into_iter().map(|(q, s)| shaped(cut, s, q)));
                }
                Entry::Helix { r, angle } => {
                    if chain.entry_room < 2.0 * r {
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            entry_at("/helix/r"),
                            format!(
                                "a helix of radius {r} mm needs {} mm of room at the entry {start}; there is {:.3} mm (use a ramp)",
                                2.0 * r,
                                chain.entry_room
                            ),
                        ));
                    }
                    let (down, flat) = entry::helix(pts, &shapes, at.z, r, angle).map_err(|m| {
                        StrategyError::new(code::INVALID_VALUE, entry_at("/helix"), m)
                    })?;
                    items.extend(down.into_iter().map(|(q, s)| shaped(ramp, s, q)));
                    items.extend(flat.into_iter().map(|(q, s)| shaped(cut, s, q)));
                }
            }
        }
        // A link out replaces the chain's exit.
        let kept = rest.len().saturating_sub(link_out.map_or(0, |l| l.exit));
        for (k, &q) in rest.iter().take(kept).enumerate() {
            let shape = shapes.get(k + 1).copied().unwrap_or(Shape::Line);
            // A straight move of the chain up along the axis leaves the material (a waterline
            // loop's exit): it is fed like a plunge, the feed meant for moves along the axis.
            let up = matches!(shape, Shape::Line)
                && path
                    .get(k)
                    .is_some_and(|&p| p.x == q.x && p.y == q.y && q.z > p.z);
            let kind = if up { plunge } else { kind_of(k + 1) };
            items.push(shaped(kind, shape, q));
        }
        if let Some(seconds) = chain.dwell {
            items.push(Item::Dwell { seconds });
        }
        at = rest
            .get(..kept)
            .and_then(|r| r.last())
            .copied()
            .unwrap_or(start);
        linked_in = false;
        if let Some(l) = link_out {
            let class = MoveKind::Feed {
                f: p.feeds.cut,
                class: FeedClass::Link,
            };
            items.extend(l.points.iter().map(|&q| mv(class, q)));
            at = l.points.last().copied().unwrap_or(at);
            linked_in = true;
            continue;
        }
        // Full retract: straight up to safe_z.
        if at.z < safe {
            at = Vec3::new(at.x, at.y, safe);
            items.push(rapid(at));
        }
    }
    Ok(Linked {
        items,
        end: Pose::new(at, UnitVec3::Z),
    })
}

/// The keep-down link taken after each of `chains` (in linking order), `None` where the chain
/// retracts: every link the strategy offers that meets the conditions of the module note.
fn taken_links<'a>(
    toolpath: &'a Toolpath,
    chains: &[&Chain],
    p: &LinkParams,
) -> Vec<Option<&'a Link>> {
    let mut out: Vec<Option<&Link>> = vec![None; chains.len()];
    if p.linking.retract != Retract::KeepDown
        || toolpath.reorder
        || p.linking.lead_in.is_some()
        || p.linking.lead_out.is_some()
    {
        return out;
    }
    let budget = keep_down_budget(p.tool_radius);
    for l in &toolpath.links {
        let (Some(chain), Some(next)) = (chains.get(l.after), chains.get(l.after.wrapping_add(1)))
        else {
            continue;
        };
        if chain.dwell.is_some() {
            continue;
        }
        // The chain's last point the link keeps: at least its first.
        let kept = chain
            .points
            .len()
            .checked_sub(1)
            .and_then(|n| n.checked_sub(l.exit));
        let Some(&from) = kept.and_then(|k| chain.points.get(k)) else {
            continue;
        };
        let (Some(&to), Some(&start)) = (l.points.last(), next.points.first()) else {
            continue;
        };
        let fits = to == start && (to.xy() - from.xy()).length() <= budget;
        let ramps = std::iter::once(from)
            .chain(l.points.iter().copied())
            .zip(l.points.iter().copied())
            .all(|(a, b)| descent_deg(a, b) <= p.ramp_limit);
        let finite = l.points.iter().all(|q| q.is_finite());
        if fits
            && ramps
            && finite
            && let Some(slot) = out.get_mut(l.after)
        {
            *slot = Some(l);
        }
    }
    out
}

/// How steeply the move from `a` to `b` descends along +Z, in degrees from the plane (0 for a
/// level or rising move, 90 for a plunge).
fn descent_deg(a: Vec3, b: Vec3) -> f64 {
    let down = a.z - b.z;
    if down <= 0.0 {
        return 0.0;
    }
    let run = (b.xy() - a.xy()).length();
    if run <= 0.0 {
        return 90.0;
    }
    pathcraft_geom::m::atan2(down, run).to_degrees()
}

/// A lead: the points it adds before the chain's first point (lead-in) or after its last
/// (lead-out), and the shape of the move that ends the lead-in on the chain's first point or the
/// lead-out on its own end.
struct LeadPath {
    points: Vec<Vec3>,
    shape: Shape,
}

impl LeadPath {
    fn none() -> Self {
        LeadPath {
            points: vec![],
            shape: Shape::Line,
        }
    }
}

/// The leads of `chain`. A lead arc is a quarter circle on the waste side, tangent to the
/// chain's first or last move (an arc's tangent there), as one IR arc (the post writes it as
/// G2/G3, architecture §6). A lead that does not fit the room the strategy measured is an
/// error.
fn leads(
    chain: &Chain,
    axis: UnitVec3,
    l: &Linking,
    op: &str,
) -> Result<(LeadPath, LeadPath), StrategyError> {
    let mut out = (LeadPath::none(), LeadPath::none());
    for (k, lead) in [&l.lead_in, &l.lead_out].into_iter().enumerate() {
        let name = if k == 0 { "lead_in" } else { "lead_out" };
        let r = match lead {
            None => continue,
            Some(Lead::Arc { r }) => *r,
            Some(Lead::Line { length }) => {
                let line = LeadPath {
                    points: line_lead(
                        chain,
                        axis,
                        k,
                        *length,
                        &format!("{op}/linking/{name}/line/length"),
                    )?,
                    shape: Shape::Line,
                };
                if k == 0 {
                    out.0 = line;
                } else {
                    out.1 = line;
                }
                continue;
            }
        };
        let at = format!("{op}/linking/{name}/arc/r");
        let (Some(side), Some(&room)) = (chain.waste, chain.lead_room.get(k)) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "this operation has no waste side for a lead (only outside and inside profiles do)",
            ));
        };
        let (end, dir) = if k == 0 {
            (chain.points.first(), chain.start_direction(axis))
        } else {
            (chain.points.last(), chain.end_direction(axis))
        };
        let (Some(&p), Some(dir)) = (end, dir) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "a lead needs a chain with a move",
            ));
        };
        if room < r {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "a lead arc of radius {r} mm does not fit at {p}; there is room for {room:.3} mm"
                ),
            ));
        }
        // Direction of travel at that end, and the waste-side normal.
        let len = Vec2::new(dir.x, dir.y).length();
        if len <= 1e-9 {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "the chain's end move has no length",
            ));
        }
        let u = Vec2::new(dir.x, dir.y) * (1.0 / len);
        let left = u.perp();
        let nrm = if side == Side::Left { left } else { -left };
        let centre = Vec2::new(p.x, p.y) + nrm * r;
        // A quarter turn, counter-clockwise when the centre is on the left: the lead-in starts
        // a quarter turn before the chain's end point, the lead-out ends a quarter turn after.
        let ccw = side == Side::Left;
        let quarter = if k == 0 { -90.0 } else { 90.0 };
        let (s, c) = pathcraft_geom::m::sin_cos_deg(if ccw { quarter } else { -quarter });
        let from = -nrm; // centre to the end point
        let v = Vec2::new(from.x * c - from.y * s, from.x * s + from.y * c);
        let e = centre + v * r;
        let lead = LeadPath {
            points: vec![Vec3::new(e.x, e.y, p.z)],
            shape: arc(centre, p.z, ccw),
        };
        if k == 0 {
            out.0 = lead;
        } else {
            out.1 = lead;
        }
    }
    Ok(out)
}

/// A straight lead of `length` along the chain's first move, ending at its first point
/// (`k` = 0), or along its last move, starting at its last point (`k` = 1), tangent to an arc
/// there; the point beyond the chain's end. It must fit the room the strategy measured.
fn line_lead(
    chain: &Chain,
    axis: UnitVec3,
    k: usize,
    length: f64,
    at: &str,
) -> Result<Vec<Vec3>, StrategyError> {
    // Away from the chain: back along the first move, on along the last (an arc's tangent).
    let (end, away) = if k == 0 {
        (
            chain.points.first(),
            chain.start_direction(axis).map(|d| -d),
        )
    } else {
        (chain.points.last(), chain.end_direction(axis))
    };
    let (Some(&p), Some(away)) = (end, away) else {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            "a lead needs a chain with a move",
        ));
    };
    let room = chain.line_room.get(k).copied().unwrap_or(0.0);
    if room < length {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            format!(
                "a line lead {length} mm long does not fit at {p}; there is room for {room:.3} mm"
            ),
        ));
    }
    let away = Vec2::new(away.x, away.y);
    let len = away.length();
    if len <= 1e-9 {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            at,
            "the chain's end move has no length",
        ));
    }
    let e = away * (length / len);
    Ok(vec![Vec3::new(p.x + e.x, p.y + e.y, p.z)])
}

/// The chains in linking order: as given, or with their groups reordered (nearest neighbour and
/// 2-opt, `order`) when the toolpath allows it. Chains of a group stay together and in order.
fn ordered(toolpath: &Toolpath, from: Vec3) -> Vec<&Chain> {
    let chains = &toolpath.chains;
    if !toolpath.reorder {
        return chains.iter().collect();
    }
    // Groups: runs of consecutive chains with the same group id.
    let mut groups: Vec<&[Chain]> = Vec::new();
    let mut start = 0;
    for i in 1..=chains.len() {
        let split = i == chains.len()
            || chains.get(i).map(|c| c.group) != chains.get(i - 1).map(|c| c.group);
        if split {
            if let Some(g) = chains.get(start..i) {
                groups.push(g);
            }
            start = i;
        }
    }
    let xy = |p: Vec3| Vec2::new(p.x, p.y);
    let entries: Vec<Vec2> = groups
        .iter()
        .map(|g| {
            g.first()
                .and_then(|c| c.points.first())
                .map_or(Vec2::ZERO, |p| xy(*p))
        })
        .collect();
    let exits: Vec<Vec2> = groups
        .iter()
        .map(|g| {
            g.last()
                .and_then(|c| c.points.last())
                .map_or(Vec2::ZERO, |p| xy(*p))
        })
        .collect();
    order::order(xy(from), &entries, &exits)
        .into_iter()
        .filter_map(|i| groups.get(i))
        .flat_map(|g| g.iter())
        .collect()
}

#[cfg(test)]
mod tests;
