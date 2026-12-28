//! Simulation of a rotary setup (M6.17, architecture §12.1): the oracle judges a setup that turns
//! the part on a rotary axis on its tri-dexel stock (D68), and playback shows that stock, never
//! a heightmap, with the part turning as the program turns it.
//!
//! * The stock is the oracle's `TriDexel` after the step asked for, from its public API only
//!   (`tri_dexel_snapshots`, `StockPlayer::tri_dexel`, M6.10): the engine simulates nothing
//!   itself (architecture §9.1).
//! * It is drawn as M5.49's mesh: every Z ray of the stock is a column of
//!   `sim_region::RegionColumns` over its cell of the oracle's lattice, so a vertical line
//!   through a cell centre crosses the mesh exactly at that ray's interval ends ([`columns`]).
//!   The commands return it as `region`, which a front end draws in place of the grid over its
//!   cells, as for a thread's region; the grid beside it holds each Z ray's top ([`tops`]), so
//!   its cells without material (`bottom`) draw nothing.
//! * The part turning (`rotary` in `sim.stock`'s path, [`Turn`]): on a chain whose only rotary
//!   joint turns the part (`Chain::single_part_rotary`), each point of the path gets the
//!   joint's value as the program commands it (`sim::Timeline::angles`), which turns the whole
//!   scene (part, stock, path and tool) about the joint's axis so that the tool stands as it
//!   does on the machine. A rotary setup on any other chain is `unsupported_axis_mode`
//!   ([`check`]), never played back without its turn.
//!
//! Source: the oracle's tri-dexel stock and forward kinematics (docs/oracle.md §2 step 1b and
//! step 3, "Snapshots" and "Playback"); the joint values of the program, a subdivided move's
//! pieces solved by `kin::ik` (architecture §12.1).

use crate::Cancel;
use crate::CommandError;
use crate::code;
use crate::sim::Simulation;
use crate::sim::Step;
use crate::sim::snapshot_at;
use crate::sim_region::RegionColumns;
use pathcraft_geom::Vec3;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::tridexel::TriDexel;
use std::collections::BTreeMap;

/// Whether the oracle judges `input` on its tri-dexel stock: a rotary setup, which has a
/// cylinder clearance (D68), the oracle's own test for a program that is not a laser's (which
/// `sim.*` never plays back on a stock).
pub fn is_rotary(input: &VerifyInput) -> bool {
    matches!(input.expect.clearance, Clearance::Cylinder { .. })
}

/// The turn of a rotary setup ([`turn_of`]): `None` on a table setup, `unsupported_axis_mode`
/// for a rotary setup whose chain has no single part-side rotary joint, which playback cannot
/// turn the part by (rule 2: refused, never shown without the turn).
pub fn check(input: &VerifyInput) -> Result<Option<Turn>, CommandError> {
    if !is_rotary(input) {
        return Ok(None);
    }
    turn_of(input).map(Some).ok_or_else(|| {
        CommandError::new(
            code::UNSUPPORTED_AXIS_MODE,
            "this setup turns the part on a rotary axis, and its machine's chain has no single \
             part-side rotary joint: playback turns the part by one such joint (M6), so it \
             shows nothing here",
        )
    })
}

/// The point of the program the stock after the first `k` of `steps` stands for: as
/// [`snapshot_at`] below the step count; after the last step, the end of the last file, which
/// is the oracle's final stock (`engine::play` takes the same point).
pub fn point_after(sim: &Simulation, steps: &[Step], k: usize) -> SnapshotAt {
    match sim.files.len().checked_sub(1) {
        Some(last) if k >= steps.len() && !steps.is_empty() => SnapshotAt {
            file: last,
            line: usize::MAX,
        },
        _ => snapshot_at(steps, k.min(steps.len())),
    }
}

/// The oracle's tri-dexel stock after the first `k` steps, for each `k` of `at` (each at most
/// the step count), in one pass ([`point_after`]); `None` where the oracle has none (a table
/// setup). Past the oracle's snapshot cap its error comes back as `invalid_params` at
/// `/at_many`; once `cancel` is set this returns `cancelled`.
pub fn tri_dexels_after(
    sim: &Simulation,
    steps: &[Step],
    at: &[usize],
    cancel: &Cancel,
) -> Result<Vec<Option<TriDexel>>, CommandError> {
    let mut points: Vec<SnapshotAt> = at.iter().map(|&k| point_after(sim, steps, k)).collect();
    points.sort_unstable();
    points.dedup();
    if sim.files.is_empty() || points.is_empty() {
        return Ok(vec![None; at.len()]);
    }
    let snaps = pathcraft_oracle::tri_dexel_snapshots(&sim.files, &sim.input, &points, cancel)
        .map_err(|e| {
            if e.code == code::CANCELLED {
                return crate::cancelled();
            }
            CommandError::new(
                code::INVALID_PARAMS,
                format!(
                    "the oracle's tri-dexel snapshots: {} ({})",
                    e.message, e.code
                ),
            )
            .at(crate::Location::Param {
                pointer: "/at_many".into(),
            })
        })?;
    Ok(at
        .iter()
        .map(|&k| {
            points
                .binary_search(&point_after(sim, steps, k))
                .ok()
                .and_then(|i| snaps.get(i).cloned().flatten())
        })
        .collect())
}

/// The top of material on each Z ray of `t`, row-major (`j · nx + i`) over its grid,
/// `-inf` where a ray holds none: the stock seen from above, as a heightmap gives it.
pub fn tops(t: &TriDexel) -> Vec<f32> {
    let g = t.grid;
    let mut out = Vec::with_capacity(g.nx.saturating_mul(g.ny));
    for j in 0..g.ny {
        for i in 0..g.nx {
            out.push(t.z_top(i, j).unwrap_or(f32::NEG_INFINITY));
        }
    }
    out
}

/// Every Z ray of `t` that holds material as a column of M5.49's mesh (module docs): ray `(i,
/// j)` of the grid is the column over lattice cell `(i0 + i, j0 + j)`, whose centre the ray
/// runs through, with the ray's intervals. A cell index beyond 64 bits is an error.
pub fn columns(t: &TriDexel) -> Result<RegionColumns, String> {
    let g = t.grid;
    let mut columns = BTreeMap::new();
    for j in 0..g.ny {
        for i in 0..g.nx {
            let iv = t.z_ray(i, j);
            if iv.is_empty() {
                continue;
            }
            let at = |k0: i64, k: usize| {
                i64::try_from(k)
                    .ok()
                    .and_then(|k| k0.checked_add(k))
                    .ok_or_else(|| format!("the Z ray ({i}, {j}) has no 64-bit cell index"))
            };
            columns.insert(
                (at(g.i0, i)?, at(g.j0, j)?),
                iv.iter()
                    .map(|&[lo, hi]| (f64::from(lo), f64::from(hi)))
                    .collect(),
            );
        }
    }
    Ok(RegionColumns {
        cell: g.cell,
        columns,
        unsupported: None,
    })
}

/// How the part turns in playback (module docs): the rotary joint that turns it and its axis
/// in the workpiece frame. A point's scene turns by the joint's angle about this line, by the
/// right-hand rule about `dir`.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// The joint's name (its G-code letter).
    pub joint: String,
    /// A point of the axis, in the workpiece frame (the joint's pivot, WCS at zero).
    pub point: Vec3,
    /// The axis's direction (unit).
    pub dir: Vec3,
}

/// The turn of `input`'s chain: its one rotary joint when that joint is part-side
/// (`Chain::single_part_rotary`, the indexed 4th axis of M6); `None` otherwise, among them a
/// chain without a rotary joint.
pub fn turn_of(input: &VerifyInput) -> Option<Turn> {
    let chain = &input.kinematics;
    let joint = chain.joints().get(chain.single_part_rotary()?)?;
    let pathcraft_kin::JointKind::Rotary { pivot, .. } = joint.kind else {
        return None;
    };
    Some(Turn {
        joint: joint.name.trim().to_owned(),
        point: pivot,
        dir: joint.dir.get(),
    })
}
