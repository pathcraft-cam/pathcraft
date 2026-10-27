//! Leads, ramps, retracts and ordering (architecture §2).
//!
//! v1 (M0) links chains with the strict rapid policy of architecture §3: every rapid moves only
//! along the tool axis or only across it at `safe_z`, and a rapid descent stops `RAPID_STANDOFF`
//! above the remaining material; the rest of the way down is a plunge at the plunge feed. Between
//! chains the tool retracts fully to `safe_z`. Ramps, helices, leads and other retract modes
//! return `unsupported` until they land (M1).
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
use pathcraft_strategy::Chain;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::Toolpath;
use pathcraft_strategy::code;

/// A rapid descent stops this far above the remaining material (oracle.md §3, rapid clearance).
pub const RAPID_STANDOFF: f64 = 1.0;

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
    Item::Move(Move {
        kind,
        shape: Shape::Line,
        to: Pose::new(p, UnitVec3::Z),
        hint: vec![],
    })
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
        Retract::KeepDown => return unsupported("retract", "keep-down linking"),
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
    for chain in ordered(toolpath, from.p) {
        // The chain with its leads: lead-in arc, the cut, lead-out arc.
        let (lead_in, lead_out) = leads(chain, &p.linking, op)?;
        let n_in = lead_in.len();
        let n_cut = chain.points.len();
        let mut path: Vec<Vec3> = lead_in;
        path.extend(chain.points.iter().copied());
        path.extend(lead_out);
        // The kind of the move that ends at point k: the move onto the cut's first point is
        // still the lead-in.
        let kind_of = |k: usize| {
            if n_in > 0 && k <= n_in {
                lead_feed
            } else if k < n_in + n_cut {
                cut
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
        if at.z != safe {
            at = Vec3::new(at.x, at.y, safe);
            items.push(rapid(at));
        }
        if (at.x, at.y) != (start.x, start.y) {
            at = Vec3::new(start.x, start.y, safe);
            items.push(rapid(at));
        }
        let stop = start.z.max(floor);
        if stop < at.z {
            at = Vec3::new(start.x, start.y, stop);
            items.push(rapid(at));
        }
        if start.z < at.z {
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
                    let (down, back) = entry::ramp(pts, at.z, angle).map_err(|m| {
                        StrategyError::new(code::INVALID_VALUE, entry_at("/ramp/angle"), m)
                    })?;
                    items.extend(down.into_iter().map(|q| mv(ramp, q)));
                    items.extend(back.into_iter().map(|q| mv(cut, q)));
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
                    let (down, flat) = entry::helix(pts, at.z, r, angle).map_err(|m| {
                        StrategyError::new(code::INVALID_VALUE, entry_at("/helix"), m)
                    })?;
                    items.extend(down.into_iter().map(|q| mv(ramp, q)));
                    items.extend(flat.into_iter().map(|q| mv(cut, q)));
                }
            }
        }
        for (k, &q) in rest.iter().enumerate() {
            items.push(mv(kind_of(k + 1), q));
        }
        if let Some(seconds) = chain.dwell {
            items.push(Item::Dwell { seconds });
        }
        at = rest.last().copied().unwrap_or(start);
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

/// The lead arcs of `chain` (points before its first and after its last point), quarter
/// circles on its waste side, tangent to its first and last moves. A lead that does not fit the
/// room the strategy measured is an error.
fn leads(chain: &Chain, l: &Linking, op: &str) -> Result<(Vec<Vec3>, Vec<Vec3>), StrategyError> {
    let mut out = (Vec::new(), Vec::new());
    for (k, lead) in [&l.lead_in, &l.lead_out].into_iter().enumerate() {
        let name = if k == 0 { "lead_in" } else { "lead_out" };
        let r = match lead {
            None => continue,
            Some(Lead::Arc { r }) => *r,
            Some(Lead::Line { length }) => {
                let line = line_lead(
                    chain,
                    k,
                    *length,
                    &format!("{op}/linking/{name}/line/length"),
                )?;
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
        let n = chain.points.len();
        let (a, b) = if k == 0 {
            (chain.points.first(), chain.points.get(1))
        } else {
            (
                n.checked_sub(1).and_then(|i| chain.points.get(i)),
                n.checked_sub(2).and_then(|i| chain.points.get(i)),
            )
        };
        let (Some(&p), Some(&q)) = (a, b) else {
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
        let dir = if k == 0 { q - p } else { p - q };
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
        // Quarter turn: counter-clockwise when the centre is on the left.
        let turn = if side == Side::Left { 1.0 } else { -1.0 };
        let steps = lead_steps(r);
        let arc: Vec<Vec3> = (0..=steps)
            .map(|i| {
                // From the point a quarter turn before (lead-in) up to the end, or from the end
                // on for a quarter turn (lead-out).
                let t = if k == 0 {
                    i as f64 / steps as f64 - 1.0
                } else {
                    i as f64 / steps as f64
                };
                let ang = turn * t * pathcraft_geom::m::PI / 2.0;
                let (s, c) = (pathcraft_geom::m::sin(ang), pathcraft_geom::m::cos(ang));
                let from = -nrm; // centre to the end point
                let v = Vec2::new(from.x * c - from.y * s, from.x * s + from.y * c);
                let q = centre + v * r;
                Vec3::new(q.x, q.y, p.z)
            })
            .collect();
        if k == 0 {
            let mut arc = arc;
            arc.pop(); // the chain's first point follows
            out.0 = arc;
        } else {
            out.1 = arc.into_iter().skip(1).collect();
        }
    }
    Ok(out)
}

/// A straight lead of `length` along the chain's first move, ending at its first point
/// (`k` = 0), or along its last move, starting at its last point (`k` = 1); the point beyond
/// the chain's end. It must fit the room the strategy measured.
fn line_lead(chain: &Chain, k: usize, length: f64, at: &str) -> Result<Vec<Vec3>, StrategyError> {
    let n = chain.points.len();
    let (end, next) = if k == 0 {
        (chain.points.first(), chain.points.get(1))
    } else {
        (
            n.checked_sub(1).and_then(|i| chain.points.get(i)),
            n.checked_sub(2).and_then(|i| chain.points.get(i)),
        )
    };
    let (Some(&p), Some(&q)) = (end, next) else {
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
    let away = Vec2::new(p.x - q.x, p.y - q.y);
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

/// Chords per quarter circle of radius `r`, each within 0.002 mm of the arc (inside it, in the
/// room the strategy measured).
fn lead_steps(r: f64) -> usize {
    let tol = 0.002;
    let step = if tol >= r {
        pathcraft_geom::m::PI / 2.0
    } else {
        2.0 * pathcraft_geom::m::acos(1.0 - tol / r)
    };
    ((pathcraft_geom::m::PI / 2.0 / step).ceil() as usize).clamp(1, 10_000)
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
