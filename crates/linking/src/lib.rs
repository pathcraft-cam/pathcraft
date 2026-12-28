//! Leads, ramps, retracts and ordering (architecture §2).
//!
//! Chains are linked with the strict rapid policy of architecture §3: every rapid moves only
//! along the tool axis or only across it at `safe_z`, and a rapid descent stops `RAPID_STANDOFF`
//! above the remaining material; the rest of the way down is a plunge, a ramp or a helix. Between
//! chains the tool retracts fully to `safe_z`. `retract: minimum` and the rapids of a setup that
//! uses it are judged under the keep-down policy instead ([`minimum`]): the tool lifts only as
//! high as the material and fixtures in between need, and every descent stops clear of them.
//!
//! **Keep-down links** (`retract: keep_down`, architecture §3). A strategy that cuts along a
//! surface offers a link from a chain to the next one ([`pathcraft_strategy::Link`]): feed moves
//! along that surface, never a straight chord across it (drop-cutter and waterline follow the
//! drop-cutter surface of the part plus its allowance, `pathcraft_strategy::dropcutter`). Linking
//! takes the link in place of the chain's exit, the retract, the rapids and the next chain's
//! entry when all of these hold, and retracts fully otherwise:
//!
//! * its two chains stay next to each other: the chains keep their order (`reorder` off), or
//!   the link joins two chains of one group, which linking moves whole and keeps in order
//!   (`reorder` on; a link across groups is refused); the operation has no leads and the first
//!   chain no dwell, and the moves the link replaces go straight up;
//! * its ends lie at most [`keep_down_budget`] apart in the plane: [`KEEP_DOWN_DIAMETERS`] tool
//!   diameters (the diameter the strategy measures with: the engine passes the effective radius,
//!   and twice it is the effective diameter exactly), so a link crosses a band the operation
//!   leaves out (a slope range) or joins two waterline levels, but never runs across the part
//!   where a retract and a rapid are the shorter way;
//! * no point of it lies more than [`KEEP_DOWN_BELOW`] below the lower of its ends: a link never
//!   reaches down to a floor beside a wall through material the operation has not cut, and a
//!   waterline link descends at most from one level to the next;
//! * no move of it descends more steeply than the operation's entry may (a plunge entry: the
//!   tool's ramp limit, its `max_ramp_angle`, 90° for a centre-cutting tool; a ramp or helix:
//!   its angle), since a link may run through material the operation has not cut yet.
//!
//! Between two levels of one closed loop (a profile's levels: consecutive chains of one group,
//! the next starting right below the last point of the one before) no link is needed: under
//! `keep_down`, without leads, the tool stays down and the next level's own entry (plunge or
//! ramp, at its feed and angle) starts from where it is, through the slot just cut, instead of
//! after a retract and a rapid descent to 1 mm above it.
//!
//! A link's moves are `Link` feed moves: descending ones at the entry's feed (the plunge feed for
//! a plunge entry, the ramp feed for a ramp or helix), level and rising ones at the cut feed, all
//! within the machine's limits like every feed ([`limit_feeds`]); the oracle judges them like any
//! cut. The moves between chains that still retract under `keep_down` are counted in an info
//! ([`KEEP_DOWN_RETRACTS`]) by reason, also when the operation offers no links at all.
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
pub mod keep_out;
pub mod laser;
pub mod minimum;
pub mod order;
pub mod pose;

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
use pathcraft_strategy::Diagnostic;
use pathcraft_strategy::Link;
use pathcraft_strategy::Severity;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::Toolpath;
use pathcraft_strategy::code;

pub use feed::FeedLimits;
pub use feed::Limited;
pub use feed::limit_feeds;
pub use laser::LaserLinkParams;
pub use laser::beam_over_limit;
pub use laser::link_laser;
pub use minimum::KeepDownFixture;
pub use minimum::KeepDownRapids;
pub use minimum::MINIMUM_RETRACTS;
pub use pose::PoseLinkParams;
pub use pose::PoseLinked;
pub use pose::limit_pose_feeds;
pub use pose::link_poses;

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
    /// JSON pointer of the clearance value `safe_z` comes from, for errors:
    /// `…/clearance/plane/safe_z`, or `…/clearance/cylinder/safe_r` in an operation frame of a
    /// rotary setup, where the cylinder's tangent height is `safe_z` (architecture §12.1).
    pub clearance_pointer: String,
    /// The clearance height (mm) along the tool axis.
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
    /// Notes on the linking (`keep_down`'s retracts).
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) fn mv(kind: MoveKind, p: Vec3) -> Item {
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

/// Links `toolpath` starting from `from`, which must be on the tool axis +Z, in a setup whose
/// rapids are judged under the strict policy (architecture §3). `retract: minimum` needs the
/// setup's keep-down rapids ([`link_keep_down`]); here it retracts fully, with an info.
pub fn link(toolpath: &Toolpath, p: &LinkParams, from: Pose) -> Result<Linked, StrategyError> {
    link_with(toolpath, p, from, None)
}

/// Links `toolpath` as [`link`] does, in a setup that uses `retract: minimum`, whose rapids are
/// judged under the keep-down policy (the module note of [`minimum`]): `retract: minimum`
/// lifts only as high as `rapids` needs, every descent stops clear of its material and
/// fixtures, and every traverse at `safe_z` is checked against them. `rapids`' material is
/// lowered by each chain of `tool` once it is linked, for the operations that follow.
pub fn link_keep_down(
    toolpath: &Toolpath,
    p: &LinkParams,
    from: Pose,
    rapids: &mut KeepDownRapids,
    tool: &pathcraft_tool::Tool,
) -> Result<Linked, StrategyError> {
    link_with(toolpath, p, from, Some((rapids, tool)))
}

/// How `retract: minimum` linked the moves between chains, counted (an info).
#[derive(Debug, Default)]
struct MinimumCount {
    /// Lifted below `safe_z`.
    low: usize,
    /// Retracted fully: the material or a fixture in between stands within the clearance of
    /// `safe_z`.
    high: usize,
}

fn link_with(
    toolpath: &Toolpath,
    p: &LinkParams,
    from: Pose,
    mut keep: Option<(&mut KeepDownRapids, &pathcraft_tool::Tool)>,
) -> Result<Linked, StrategyError> {
    let op = p.op_pointer.as_str();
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
        Retract::Minimum | Retract::KeepDown => {}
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
    let order = ordered(toolpath, from.p);
    let chains: Vec<&Chain> = order
        .iter()
        .filter_map(|&i| toolpath.chains.get(i))
        .collect();
    // Where the tool stays down from one level of a loop to the next (keep-down only).
    let stays = level_stays(&chains, p);
    // The link taken after each chain, in linking order (keep-down only).
    let (taken, mut diagnostics) = taken_links(toolpath, &order, p, &stays);
    // `retract: minimum`: lifts between chains, with the setup's keep-down rapids.
    let minimum = p.linking.retract == Retract::Minimum;
    let body = keep
        .as_ref()
        .map_or(minimum::Body { parts: Vec::new() }, |(_, t)| {
            minimum::body(t)
        });
    let mut counted = MinimumCount::default();
    if minimum && keep.is_none() && chains.len() > 1 {
        diagnostics.push(Diagnostic {
            severity: Severity::Info,
            code: MINIMUM_RETRACTS,
            pointer: format!("{}/linking/retract", p.op_pointer),
            message: "minimum: no model of the material is given here, so the tool retracts \
                      fully between every pair of cuts"
                .to_owned(),
            at: None,
        });
    }
    // Whether the chain being linked was reached by a keep-down link (it is then entered there).
    let mut linked_in = false;
    // Whether the tool stayed down above the chain's first point (its entry starts there).
    let mut stay_in = false;
    for (i, &chain) in chains.iter().enumerate() {
        let link_out = taken.get(i).and_then(|l| l.as_ref());
        let stay_out = link_out.is_none() && stays.get(i).copied().unwrap_or(false);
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
        // Entries, leads and plunges are a cutter's; a beam's chains are `link_laser`'s, and
        // their power is never dropped to link them as a cutter's (AGENTS.md rule 2).
        if chain.is_laser() {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                op,
                "a laser's chains (moves with a beam power) are linked by `link_laser`, not as \
                 a cutter's",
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
        if let Some((k, _)) = keep.as_ref() {
            k.checkpoint(op)?;
        }
        let mut floor = chain.material_top + RAPID_STANDOFF;
        if floor > safe {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                p.clearance_pointer.clone(),
                format!(
                    "the clearance height {safe} is less than {RAPID_STANDOFF} mm above the material at {}",
                    chain.material_top
                ),
            ));
        }
        // Under the keep-down policy a descent is swept grown by the clearance too (D121, Q2
        // (b)): it stops clear of the material and fixtures within its reach.
        if let Some((k, _)) = keep.as_ref() {
            let need = k.need(start.xy(), start.xy(), &body);
            if need.z > safe {
                return Err(minimum::safe_too_low(
                    k,
                    safe,
                    &need,
                    &format!(
                        "over the start of a cut at ({:.3}, {:.3})",
                        start.x, start.y
                    ),
                ));
            }
            floor = floor.max(need.z);
        }
        // Up along the axis, across at safe_z, down along the axis: never two at once. A link
        // ended on the chain's first point; a stay left the tool right above it, where the
        // entry starts.
        let down = linked_in || stay_in;
        // `retract: minimum` after a chain: lower than safe_z where the material and fixtures
        // in between allow, along one axis and then the other.
        let mut lifted = false;
        if !down
            && minimum
            && at.z < safe
            && let Some((k, _)) = keep.as_ref()
        {
            let stop = start.z.max(floor);
            match minimum_legs(k, at, start, &body, stop) {
                Some((h, legs)) if h < safe => {
                    if at.z < h {
                        at = Vec3::new(at.x, at.y, h);
                        items.push(rapid(at));
                    }
                    for q in legs {
                        if (q.x, q.y) != (at.x, at.y) {
                            at = Vec3::new(q.x, q.y, at.z);
                            items.push(rapid(at));
                        }
                    }
                    counted.low += 1;
                    lifted = true;
                }
                _ => counted.high += 1,
            }
        }
        if !down && !lifted && at.z != safe {
            at = Vec3::new(at.x, at.y, safe);
            items.push(rapid(at));
        }
        if !down && !lifted && (at.x, at.y) != (start.x, start.y) {
            // A traverse at safe_z keeps the clearance from what it passes under the
            // keep-down policy.
            if let Some((k, _)) = keep.as_ref()
                && k.ceiling(&body) + k.clearance + k.margin() > safe
            {
                let need = k.need(at.xy(), start.xy(), &body);
                if need.z > safe {
                    return Err(minimum::safe_too_low(
                        k,
                        safe,
                        &need,
                        &format!(
                            "on the way from ({:.3}, {:.3}) to ({:.3}, {:.3})",
                            at.x, at.y, start.x, start.y
                        ),
                    ));
                }
            }
            at = Vec3::new(start.x, start.y, safe);
            items.push(rapid(at));
        }
        let stop = start.z.max(floor);
        if !down && stop < at.z {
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
                Entry::Helix {
                    r,
                    angle,
                    or_plunge,
                } => {
                    let need = 2.0 * r;
                    if chain.entry_room < need && or_plunge && p.ramp_limit >= 90.0 {
                        // D164 (b): this area's first cut has no room for the helix; the tool
                        // cuts at its centre, so it plunges here, and says so.
                        diagnostics.push(Diagnostic {
                            severity: Severity::Info,
                            code: HELIX_PLUNGED,
                            pointer: entry_at("/helix/r"),
                            message: format!(
                                "the area entered at {start} has {:.3} mm of room for the helix, which \
                                 needs {need} mm (twice its radius {r} mm): it is entered with a \
                                 plunge there",
                                chain.entry_room
                            ),
                            // `start` is in the operation frame; the place a front end shows
                            // is the workpiece frame's, which linking does not know here.
                            at: None,
                        });
                        items.push(mv(plunge, start));
                    } else if chain.entry_room < need {
                        let plunge_too = if or_plunge {
                            "; a plunge is not possible either: the tool does not cut at its centre"
                        } else {
                            ""
                        };
                        return Err(StrategyError::new(
                            code::INVALID_VALUE,
                            entry_at("/helix/r"),
                            format!(
                                "a helix of radius {r} mm needs {need} mm of room at the entry {start}; there is {:.3} mm (use a ramp){plunge_too}",
                                chain.entry_room
                            ),
                        ));
                    } else {
                        let (down, flat) =
                            entry::helix(pts, &shapes, at.z, r, angle).map_err(|m| {
                                StrategyError::new(code::INVALID_VALUE, entry_at("/helix"), m)
                            })?;
                        items.extend(down.into_iter().map(|(q, s)| shaped(ramp, s, q)));
                        items.extend(flat.into_iter().map(|(q, s)| shaped(cut, s, q)));
                    }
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
        stay_in = false;
        if let Some((k, t)) = keep.as_mut() {
            k.cut(chain, t, toolpath, op);
        }
        if stay_out {
            // Down to the next level from here, by its own entry.
            stay_in = true;
            continue;
        }
        if let Some(l) = link_out {
            // Down at the entry's feed, level and up at the cut feed.
            let (_, down_feed) = descent(p);
            let mut from = at;
            for &q in &l.points {
                let f = if q.z < from.z { down_feed } else { p.feeds.cut };
                items.push(mv(
                    MoveKind::Feed {
                        f,
                        class: FeedClass::Link,
                    },
                    q,
                ));
                from = q;
            }
            at = l.points.last().copied().unwrap_or(at);
            linked_in = true;
            continue;
        }
        // `retract: minimum`: the lift to the next chain decides how high (after the last, the
        // next operation's first lift, where it holds the tool down).
        if minimum
            && let Some((k, _)) = keep.as_ref()
            && (i + 1 < chains.len() || k.hold_end)
        {
            continue;
        }
        // Full retract: straight up to safe_z.
        if at.z < safe {
            at = Vec3::new(at.x, at.y, safe);
            items.push(rapid(at));
        }
    }
    // The tool ends at safe_z unless the next operation's first lift starts where it is: a
    // last chain with no path, or a stay or link out of the last one, ends the loop with the
    // tool down.
    let held = minimum && keep.as_ref().is_some_and(|(k, _)| k.hold_end);
    if !held && at.z < safe {
        at = Vec3::new(at.x, at.y, safe);
        items.push(rapid(at));
    }
    if minimum && let Some((k, _)) = keep.as_ref() {
        let gaps = counted.low + counted.high;
        if gaps > 0 {
            let mut message = format!(
                "minimum: the tool lifts below safe_z between {} of {gaps} pairs of cuts",
                counted.low
            );
            if counted.high > 0 {
                message.push_str(&format!(
                    "; between {} it retracts fully, since the material or a fixture in between \
                     stands within {} mm (the keep-down clearance and a margin) of safe_z",
                    counted.high,
                    k.clearance + k.margin()
                ));
            }
            if let Some(why) = &k.stopped {
                message.push_str(&format!(
                    "; the material model stopped following the cuts ({why}), so the lifts \
                     clear more material than is left"
                ));
            }
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                code: MINIMUM_RETRACTS,
                pointer: format!("{}/linking/retract", p.op_pointer),
                message,
                at: None,
            });
        }
    }
    Ok(Linked {
        items,
        end: Pose::new(at, UnitVec3::Z),
        diagnostics,
    })
}

/// The height and the corners of a `retract: minimum` lift from `a` (a chain's end) to above
/// `b` (the next chain's start), whose descent stops at `stop`: across along x then y, or y then
/// x, whichever pair of strips (each a dog-leg box of its own) needs the lower height; the
/// height at least `a`'s and `stop`. The corners end above `b`. `None` for a height that is not
/// a finite number.
fn minimum_legs(
    k: &KeepDownRapids,
    a: Vec3,
    b: Vec3,
    body: &minimum::Body,
    stop: f64,
) -> Option<(f64, Vec<Vec2>)> {
    let (a2, b2) = (a.xy(), b.xy());
    let x_first = Vec2::new(b2.x, a2.y);
    let y_first = Vec2::new(a2.x, b2.y);
    let over = |c: Vec2| k.need(a2, c, body).z.max(k.need(c, b2, body).z);
    let (hx, hy) = (over(x_first), over(y_first));
    let (h, corner) = if hy < hx {
        (hy, y_first)
    } else {
        (hx, x_first)
    };
    let h = h.max(a.z).max(stop);
    h.is_finite().then(|| (h, vec![corner, b2]))
}

/// A keep-down link may dip this far (mm) below the lower of its two ends: the rounding between
/// a chain's own surface and the drop-cutter surface the link follows (a waterline vertex lies a
/// margin outside its contour), never a way down to a floor below the chains.
pub const KEEP_DOWN_BELOW: f64 = pathcraft_strategy::KEEP_DOWN_BELOW;

/// Diagnostic: an area entered with a plunge because its first cut had no room for the helix
/// of an entry with `or_plunge` (D164 (b)), an info naming the place, the room and the helix's
/// width.
pub const HELIX_PLUNGED: &str = "helix_plunged";

/// Diagnostic: under `keep_down`, how many moves between chains still retract fully, and why
/// (an info, so that no link is dropped silently).
pub const KEEP_DOWN_RETRACTS: &str = "keep_down_retracts";

/// Why moves between chains retract under `keep_down`, counted.
#[derive(Debug, Default)]
struct Refused {
    /// Gaps between chains the strategy offered no link for.
    unoffered: usize,
    /// Links between chains of two groups, which linking reorders (counted where the two chains
    /// still come one after the other; elsewhere a link is `other`).
    across: usize,
    /// Links whose ends lie beyond the budget, or that do not end on the next chain.
    budget: usize,
    /// Links that dip below the lower of their ends.
    below: usize,
    /// Links with a descent steeper than the entry allows.
    steep: usize,
    /// Links linking cannot take as given (a dwell, an exit that is not a move straight up, a
    /// non-finite point, an index past the chains).
    other: usize,
}

/// The steepest descent (degrees from the plane) a keep-down link may make, and the feed of its
/// descending moves: those of the operation's entry (a plunge entry: the tool's ramp limit at the
/// plunge feed; a ramp or helix: its angle, within the tool's limit, at the ramp feed).
fn descent(p: &LinkParams) -> (f64, f64) {
    let ramp_feed = p.feeds.ramp.unwrap_or(p.feeds.plunge);
    match p.linking.entry {
        Entry::Plunge => (p.ramp_limit, p.feeds.plunge),
        Entry::Ramp { angle } | Entry::Helix { angle, .. } => (angle.min(p.ramp_limit), ramp_feed),
    }
}

/// The keep-down link taken after each chain in linking order (`order`: the toolpath's chain
/// indices in that order), `None` where the chain retracts: every link the strategy offers that
/// meets the conditions of the module note; and the info on the moves between chains that still
/// retract.
fn taken_links<'a>(
    toolpath: &'a Toolpath,
    order: &[usize],
    p: &LinkParams,
    stays: &[bool],
) -> (Vec<Option<&'a Link>>, Vec<Diagnostic>) {
    let all = &toolpath.chains;
    let mut out: Vec<Option<&Link>> = vec![None; order.len()];
    let chains = order.len();
    if p.linking.retract != Retract::KeepDown {
        return (out, vec![]);
    }
    let gaps = chains.saturating_sub(1);
    let stayed = stays.iter().take(gaps).filter(|s| **s).count();
    let note = |message: String| Diagnostic {
        severity: Severity::Info,
        code: KEEP_DOWN_RETRACTS,
        pointer: format!("{}/linking/retract", p.op_pointer),
        message,
        at: None,
    };
    // Reordered cuts keep only the links within a group; an operation that offers none is told
    // so as before.
    let why = if toolpath.reorder && toolpath.links.is_empty() {
        Some("its cuts are reordered")
    } else if p.linking.lead_in.is_some() || p.linking.lead_out.is_some() {
        Some("it has leads")
    } else {
        None
    };
    if let Some(why) = why {
        let retracting = gaps.saturating_sub(stayed);
        let notes = if retracting > 0 {
            vec![note(format!(
                "keep_down: the tool retracts fully between {retracting} of {gaps} pairs of \
                 cuts because {why}; it stays down from one level of a closed loop to the next \
                 below it, and along the links of raster finishing and waterline without \
                 leads (within a group where linking reorders the cuts)"
            ))]
        } else {
            vec![]
        };
        return (out, notes);
    }
    let budget = keep_down_budget(p.tool_radius);
    let (steepest, _) = descent(p);
    let mut refused = Refused::default();
    // Where each chain of the toolpath comes in linking order.
    let mut at = vec![usize::MAX; all.len()];
    for (k, &i) in order.iter().enumerate() {
        if let Some(slot) = at.get_mut(i) {
            *slot = k;
        }
    }
    let mut offered = vec![false; chains];
    for l in &toolpath.links {
        let (Some(chain), Some(next)) = (all.get(l.after), all.get(l.after.wrapping_add(1))) else {
            refused.other += 1;
            continue;
        };
        // Its place in linking order: the chain's, and the next chain right after it. Linking
        // moves groups whole and keeps their order, so a link within a group keeps its two
        // chains next to each other; a link across groups is refused when the groups move.
        let Some(&k) = at.get(l.after).filter(|&&k| k != usize::MAX) else {
            refused.other += 1;
            continue;
        };
        let adjacent = at.get(l.after.wrapping_add(1)) == Some(&k.wrapping_add(1));
        if !adjacent {
            refused.other += 1;
            continue;
        }
        if let Some(o) = offered.get_mut(k) {
            *o = true;
        }
        if toolpath.reorder && chain.group != next.group {
            refused.across += 1;
            continue;
        }
        // The chain's last point the link keeps: at least its first.
        let kept = chain
            .points
            .len()
            .checked_sub(1)
            .and_then(|n| n.checked_sub(l.exit));
        let Some(&from) = kept.and_then(|k| chain.points.get(k)) else {
            refused.other += 1;
            continue;
        };
        // The moves the link replaces go straight up from there.
        let dropped = kept.and_then(|k| chain.points.get(k..)).unwrap_or(&[]);
        let straight_up = dropped
            .windows(2)
            .all(|w| matches!(w, [a, b] if a.x == b.x && a.y == b.y && b.z > a.z));
        let finite = l.points.iter().all(|q| q.is_finite());
        if chain.dwell.is_some() || !straight_up || !finite {
            refused.other += 1;
            continue;
        }
        let (Some(&to), Some(&start)) = (l.points.last(), next.points.first()) else {
            refused.other += 1;
            continue;
        };
        if to != start || (to.xy() - from.xy()).length() > budget {
            refused.budget += 1;
            continue;
        }
        let lowest = from.z.min(to.z) - KEEP_DOWN_BELOW;
        if l.points.iter().any(|q| q.z < lowest) {
            refused.below += 1;
            continue;
        }
        let steep = std::iter::once(from)
            .chain(l.points.iter().copied())
            .zip(l.points.iter().copied())
            .any(|(a, b)| descent_deg(a, b) > steepest);
        if steep {
            refused.steep += 1;
            continue;
        }
        if let Some(slot) = out.get_mut(k) {
            *slot = Some(l);
        }
    }
    refused.unoffered = offered
        .iter()
        .zip(stays.iter().chain(std::iter::repeat(&false)))
        .take(gaps)
        .filter(|(o, s)| !**o && !**s)
        .count();
    let retracting =
        refused.unoffered + refused.across + refused.budget + refused.below + refused.steep;
    let mut notes = Vec::new();
    if retracting + refused.other > 0 {
        let mut parts = Vec::new();
        for (n, what) in [
            (refused.across, "the link joins cuts of two groups that linking reorders".to_owned()),
            (refused.unoffered, "the operation offers no link (an operation that cuts along a surface says why in its `keep_down_withheld` note; others offer none)".to_owned()),
            (refused.budget, format!("the cuts lie more than the keep-down budget of {} mm apart", budget)),
            (refused.below, "the link would dip below both of its ends".to_owned()),
            (refused.steep, format!("the link descends more steeply than the entry allows ({steepest}°)")),
            (refused.other, "the link does not fit the cuts as given".to_owned()),
        ] {
            if n > 0 {
                parts.push(format!("{n} where {what}"));
            }
        }
        notes.push(note(format!(
            "keep_down: the tool retracts fully between {} of {gaps} pairs of cuts: {}",
            retracting + refused.other,
            parts.join("; ")
        )));
    }
    (out, notes)
}

/// Whether the tool stays down after each of `chains` (in linking order), under `keep_down`:
/// where the next chain belongs to the same group and starts right below the chain's last
/// point (the next level of a closed loop: the same point in the plane, lower), there are no
/// leads and the chain has no dwell. The next chain's entry (plunge, ramp) then starts from
/// where the tool is, at the entry's feed and angle as after a rapid descent, through the slot
/// the chain above has just cut: no retract and no rapids, and the descent ends on the next
/// chain's start, the lower of the two cuts.
fn level_stays(chains: &[&Chain], p: &LinkParams) -> Vec<bool> {
    let mut out = vec![false; chains.len()];
    if p.linking.retract != Retract::KeepDown
        || p.linking.lead_in.is_some()
        || p.linking.lead_out.is_some()
    {
        return out;
    }
    for (i, pair) in chains.windows(2).enumerate() {
        let [chain, next] = pair else { continue };
        let (Some(&end), Some(&start)) = (chain.points.last(), next.points.first()) else {
            continue;
        };
        let stays = chain.group == next.group
            && chain.dwell.is_none()
            && !chain.is_laser()
            && !next.is_laser()
            && end.is_finite()
            && start.is_finite()
            && end.x == start.x
            && end.y == start.y
            && start.z < end.z;
        if let Some(slot) = out.get_mut(i) {
            *slot = stays;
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

/// The chains' indices in linking order: as given, or with their groups reordered (nearest
/// neighbour and 2-opt, `order`) when the toolpath allows it. Chains of a group stay together and
/// in order.
pub(crate) fn ordered(toolpath: &Toolpath, from: Vec3) -> Vec<usize> {
    let chains = &toolpath.chains;
    if !toolpath.reorder {
        return (0..chains.len()).collect();
    }
    // Groups: runs of consecutive chains with the same group id.
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    let mut start = 0;
    for i in 1..=chains.len() {
        let split = i == chains.len()
            || chains.get(i).map(|c| c.group) != chains.get(i - 1).map(|c| c.group);
        if split {
            groups.push(start..i);
            start = i;
        }
    }
    let xy = |p: Vec3| Vec2::new(p.x, p.y);
    let point = |i: usize, first: bool| {
        chains
            .get(i)
            .and_then(|c| {
                if first {
                    c.points.first()
                } else {
                    c.points.last()
                }
            })
            .map_or(Vec2::ZERO, |p| xy(*p))
    };
    let entries: Vec<Vec2> = groups.iter().map(|g| point(g.start, true)).collect();
    let exits: Vec<Vec2> = groups
        .iter()
        .map(|g| point(g.end.saturating_sub(1), false))
        .collect();
    order::order(xy(from), &entries, &exits)
        .into_iter()
        .filter_map(|i| groups.get(i).cloned())
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests;
