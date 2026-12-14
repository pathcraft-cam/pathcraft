//! The keep-outs a setup's rapids are checked against (M6.12; architecture §3, D44, §12.1),
//! placed in the frame its operations are linked in.
//!
//! * **Workpiece-frame fixtures** turn with the part: the operation's context holds them as
//!   boxes in its operation frame (`Context::fixtures`).
//! * **Machine-frame fixtures** and the **body** of each mounted rotary unit (D44: a unit that is
//!   not removable, or any unit while the setup has `rotary_mounted`) stay where they are while
//!   the part turns. In every operation frame a point of the machine is at its machine
//!   coordinates minus the WCS origin's: the frame's coordinates are the linear joint values,
//!   and the rotary joint moves the part, not the tool (§12.1). The WCS origin in machine
//!   coordinates is the machine's `wcs_hint` for the setup's register; without it a machine-frame
//!   keep-out cannot be placed, which is an error, never a box left out.
//!
//! Source: the frames of architecture §12.1 (the operation frame) and D63 (the WCS origin on
//! the rotary axis); the boxes are checked by `pathcraft_linking::keep_out`.

use crate::CommandError;
use crate::code;
use crate::load::Loaded;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::Axis;
use pathcraft_job::FixtureFrame;
use pathcraft_job::FixtureShape;
use pathcraft_job::Machine;
use pathcraft_linking::keep_out::KeepOut;

/// A box from two opposite corners, in either order.
fn bounds(a: [f64; 3], b: [f64; 3], shift: Vec3) -> Aabb3 {
    let (a, b) = (Vec3::new(a[0], a[1], a[2]), Vec3::new(b[0], b[1], b[2]));
    Aabb3 {
        min: a.min(b) - shift,
        max: a.max(b) - shift,
    }
}

/// The bodies of the rotary units mounted for setup `s` (D44), named, as boxes `(min, max)` in
/// machine coordinates: a unit that is not removable is always mounted, a removable one while the
/// setup has `rotary_mounted`. Linking's keep-outs ([`machine_keep_outs`]) and the oracle's
/// machine-frame fixtures (`pipeline::verify_input`) both take them from here.
pub(crate) fn mounted_bodies(
    machine: &Machine,
    s: &pathcraft_job::Setup,
) -> Vec<(String, [f64; 3], [f64; 3])> {
    let mut out = Vec::new();
    for a in &machine.axes {
        match a {
            Axis::Linear { .. } => {}
            Axis::Rotary {
                name,
                removable,
                body,
                ..
            } => {
                if *removable && !s.rotary_mounted {
                    continue;
                }
                match body {
                    None => {}
                    Some(FixtureShape::Box { min, max }) => {
                        out.push((format!("the body of rotary unit {name}"), *min, *max));
                    }
                }
            }
        }
    }
    out
}

/// The keep-outs of setup `setup` that do not turn with the part (its machine-frame fixtures and
/// the bodies of the mounted rotary units), in WCS terms: the frame of every one of its
/// operations. Empty when there are none; an error when there are some and the WCS origin's
/// machine coordinates are unknown (no machine, or no `wcs_hint` for the setup's register).
pub(crate) fn machine_keep_outs(
    loaded: &Loaded,
    machine: Option<&Machine>,
    setup: usize,
) -> Result<Vec<KeepOut>, CommandError> {
    let Some(s) = loaded.job.setups.get(setup) else {
        return Err(CommandError::new(code::INVALID_PARAMS, "no setup"));
    };
    // The boxes in machine coordinates, with their names and where the job states them.
    let mut boxes: Vec<(String, [f64; 3], [f64; 3], String)> = Vec::new();
    for (i, f) in s.fixtures.iter().enumerate() {
        match f.frame {
            FixtureFrame::Workpiece => {}
            FixtureFrame::Machine => {
                let FixtureShape::Box { min, max } = f.shape;
                let name = if f.name.is_empty() {
                    format!("fixture {i}")
                } else {
                    format!("fixture `{}`", f.name)
                };
                boxes.push((name, min, max, format!("/setups/{setup}/fixtures/{i}")));
            }
        }
    }
    if let Some(m) = machine {
        for (name, min, max) in mounted_bodies(m, s) {
            boxes.push((name, min, max, "/machine".to_owned()));
        }
    }
    let Some((name, _, _, at)) = boxes.first() else {
        return Ok(Vec::new());
    };
    let origin = machine.and_then(|m| m.wcs_hint.get(&s.wcs.register));
    let Some(o) = origin else {
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!(
                "{name} is given in machine coordinates, and the machine has no `wcs_hint` for \
                 {:?} to place it against the part",
                s.wcs.register
            ),
        )
        .at(loaded.locate(at)));
    };
    let shift = Vec3::new(o[0], o[1], o[2]);
    if !shift.is_finite() {
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!(
                "the machine's `wcs_hint` for {:?} is not finite",
                s.wcs.register
            ),
        )
        .at(loaded.locate("/machine")));
    }
    Ok(boxes
        .into_iter()
        .map(|(name, min, max, _)| KeepOut {
            name,
            bounds: bounds(min, max, shift),
        })
        .collect())
}

/// The workpiece-frame fixtures of setup `setup` named as [`machine_keep_outs`] names its
/// boxes, with their boxes in an operation's frame (`fixtures`, the context's, in the job's
/// order of the workpiece-frame ones).
pub(crate) fn workpiece_keep_outs(
    loaded: &Loaded,
    setup: usize,
    fixtures: &[Aabb3],
) -> Vec<KeepOut> {
    let Some(s) = loaded.job.setups.get(setup) else {
        return Vec::new();
    };
    s.fixtures
        .iter()
        .enumerate()
        .filter(|(_, f)| f.frame == FixtureFrame::Workpiece)
        .zip(fixtures)
        .map(|((i, f), b)| KeepOut {
            name: if f.name.is_empty() {
                format!("fixture {i}")
            } else {
                format!("fixture `{}`", f.name)
            },
            bounds: *b,
        })
        .collect()
}
