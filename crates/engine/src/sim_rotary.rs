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
//!   joint turns the part, each point of the path gets the joint's angle, which turns the whole
//!   scene (part, stock, path and tool) about the joint's axis so that the tool stands as it
//!   does on the machine. The angle comes from the point's tool axis: the turn about the joint's
//!   axis that takes it to the tool side's +Z, unwrapped along the path from the reader's start
//!   value (0), so it is the joint's value up to whole turns. The oracle's subdivision of a
//!   rotary move (`fk::subdivide`) turns at most a quarter turn per piece, so the unwrapping
//!   follows every move the way it turns.
//!
//! Source: the oracle's tri-dexel stock and forward kinematics (docs/oracle.md §2 step 1b and
//! step 3, "Snapshots" and "Playback"); the angle of a rotation about a unit axis that takes one
//! vector onto another, from their components normal to the axis (`atan2` of the triple
//! product and the dot product).

use crate::Cancel;
use crate::CommandError;
use crate::code;
use crate::sim::Simulation;
use crate::sim::Step;
use crate::sim::snapshot_at;
use crate::sim_region::RegionColumns;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::tridexel::TriDexel;
use std::collections::BTreeMap;

/// Whether the oracle judges `input` on its tri-dexel stock: a rotary setup (a cylinder
/// clearance, D68; the oracle's own rule).
pub fn is_rotary(input: &VerifyInput) -> bool {
    matches!(input.expect.clearance, Clearance::Cylinder { .. })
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
/// runs through, with the ray's intervals.
pub fn columns(t: &TriDexel) -> RegionColumns {
    let g = t.grid;
    let mut columns = BTreeMap::new();
    for j in 0..g.ny {
        for i in 0..g.nx {
            let iv = t.z_ray(i, j);
            if iv.is_empty() {
                continue;
            }
            let (Ok(di), Ok(dj)) = (i64::try_from(i), i64::try_from(j)) else {
                continue;
            };
            columns.insert(
                (g.i0.saturating_add(di), g.j0.saturating_add(dj)),
                iv.iter()
                    .map(|&[lo, hi]| (f64::from(lo), f64::from(hi)))
                    .collect(),
            );
        }
    }
    RegionColumns {
        cell: g.cell,
        columns,
        unsupported: None,
    }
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

/// The turn of `input`'s chain: its one rotary joint when that joint is part-side and every
/// tool-side joint is linear (the indexed 4th axis, M6); `None` otherwise, among them a chain
/// without a rotary joint.
pub fn turn_of(input: &VerifyInput) -> Option<Turn> {
    let chain = &input.kinematics;
    let joints = chain.joints();
    let mut rotary = joints.iter().enumerate().filter(|(_, j)| j.is_rotary());
    let (index, joint) = rotary.next()?;
    if rotary.next().is_some() || !chain.part_side().contains(&index) {
        return None;
    }
    let pathcraft_kin::JointKind::Rotary { pivot, .. } = joint.kind else {
        return None;
    };
    Some(Turn {
        joint: joint.name.trim().to_owned(),
        point: pivot,
        dir: joint.dir.get(),
    })
}

/// The turn about `dir` (unit) that takes `a` onto `b` seen along `dir`, degrees in
/// `(-180, 180]`; `None` when either lies along `dir`.
pub fn angle_about(dir: Vec3, a: Vec3, b: Vec3) -> Option<f64> {
    let a = a - dir * a.dot(dir);
    let b = b - dir * b.dot(dir);
    if a.length() < 1e-9 || b.length() < 1e-9 {
        return None;
    }
    let deg = pathcraft_geom::m::atan2(dir.dot(a.cross(b)), a.dot(b)).to_degrees();
    deg.is_finite().then_some(deg)
}

/// The joint's angle at each of `points` (module docs), degrees: the turn that takes the
/// point's tool axis to +Z, unwrapped along the points from 0. A point whose axis lies along
/// the joint's axis keeps the angle before it.
pub fn angles(turn: &Turn, points: &[Pose]) -> Vec<f64> {
    let z = Vec3::new(0.0, 0.0, 1.0);
    let mut prev = 0.0f64;
    points
        .iter()
        .map(|p| {
            if let Some(a) = angle_about(turn.dir, p.axis.get(), z) {
                // The whole turns that bring it nearest the angle before it.
                let k = ((prev - a) / 360.0).round();
                let unwrapped = a + 360.0 * k;
                if unwrapped.is_finite() {
                    prev = unwrapped;
                }
            }
            prev
        })
        .collect()
}
