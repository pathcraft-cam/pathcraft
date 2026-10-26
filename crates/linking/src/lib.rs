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

use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Item;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use pathcraft_job::Entry;
use pathcraft_job::Feeds;
use pathcraft_job::Linking;
use pathcraft_job::Retract;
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
    match p.linking.entry {
        Entry::Plunge => {}
        Entry::Ramp { .. } => return unsupported("entry", "ramp entry"),
        Entry::Helix { .. } => return unsupported("entry", "helix entry"),
    }
    if p.linking.lead_in.is_some() {
        return unsupported("lead_in", "a lead-in");
    }
    if p.linking.lead_out.is_some() {
        return unsupported("lead_out", "a lead-out");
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

    let mut items = Vec::new();
    let mut at = from.p;
    for chain in &toolpath.chains {
        let Some((&start, rest)) = chain.points.split_first() else {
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
            items.push(mv(plunge, start));
        }
        for &q in rest {
            items.push(mv(cut, q));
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

#[cfg(test)]
mod tests;
