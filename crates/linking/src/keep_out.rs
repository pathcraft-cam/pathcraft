//! Keep-outs the links must not enter (M6.12; architecture §3 D44, §12.1): the boxes that stay
//! with the machine while the part turns, the setup's machine-frame fixtures and a mounted rotary
//! unit's `body`, given in the frame the moves are linked in. The workpiece-frame fixtures are
//! left to the oracle. A rapid that would bring the tool into one is an error at the setup's clearance,
//! never re-routed silently: the user raises the surface (or moves the fixture).
//!
//! Source: the slab method for a segment against an axis-aligned box (T. L. Kay, J. T. Kajiya,
//! "Ray tracing complex scenes", SIGGRAPH 1986; Liang–Barsky clipping). The tool is the column
//! of its radius above its tip, along the tool axis +Z: it meets a box when its tip lies within
//! the box grown by the radius across the axis and at or below the box's top, so a box is grown
//! by the radius in x and y and reaches down without limit.

use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::code;

/// A box the rapids must not enter, with a name for the message ("the rotary unit's body").
#[derive(Debug, Clone, PartialEq)]
pub struct KeepOut {
    pub name: String,
    pub bounds: Aabb3,
}

/// Checks every rapid of `items`, starting from `from` (the tool's tip, tool axis +Z), against
/// `keep_outs` for a tool of radius `radius`: the first rapid that would bring the tool into one
/// is an `invalid_value` error at `pointer` (the setup's clearance), naming the box and where.
/// Feed moves are the strategies' and their links' own, which stay inside the stock's reach.
pub fn check_keep_outs(
    items: &[Item],
    from: Vec3,
    keep_outs: &[KeepOut],
    radius: f64,
    pointer: &str,
) -> Result<(), StrategyError> {
    if keep_outs.is_empty() {
        return Ok(());
    }
    let mut at = from;
    for item in items {
        let Item::Move(m) = item else {
            continue;
        };
        let to = m.to.p;
        if matches!(m.kind, MoveKind::Rapid) {
            for k in keep_outs {
                if meets(at, to, &k.bounds, radius) {
                    // A move across meets it below the clearance height, which a higher surface
                    // clears; a move along the axis (a descent or a retract) meets it beside the
                    // cut, where only a toolpath kept farther from it helps.
                    let fix = if at.x == to.x && at.y == to.y {
                        "keep the toolpath farther from it"
                    } else if at.z == to.z {
                        "raise the clearance surface above it"
                    } else {
                        "keep the toolpath farther from it, or raise the clearance surface above it"
                    };
                    return Err(StrategyError::new(
                        code::INVALID_VALUE,
                        pointer,
                        format!(
                            "the rapid from {at} to {to} would bring the tool into {} ({} to {}); \
                             {fix}",
                            k.name, k.bounds.min, k.bounds.max
                        ),
                    ));
                }
            }
        }
        at = to;
    }
    Ok(())
}

/// Whether the column of radius `r` above the segment `a`–`b` meets `b0` (slab clipping of the
/// segment against the box grown by `r` in x and y, open below).
pub(crate) fn meets(a: Vec3, b: Vec3, b0: &Aabb3, r: f64) -> bool {
    let lo = [b0.min.x - r, b0.min.y - r, f64::NEG_INFINITY];
    let hi = [b0.max.x + r, b0.max.y + r, b0.max.z];
    let (pa, d) = ([a.x, a.y, a.z], [b.x - a.x, b.y - a.y, b.z - a.z]);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (((p, di), l), h) in pa.into_iter().zip(d).zip(lo).zip(hi) {
        if di == 0.0 {
            if p < l || p > h {
                return false;
            }
            continue;
        }
        let (mut ta, mut tb) = ((l - p) / di, (h - p) / di);
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Pose;
    use pathcraft_geom::UnitVec3;
    use pathcraft_ir::Move;
    use pathcraft_ir::Shape;

    fn rapid(x: f64, y: f64, z: f64) -> Item {
        Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Line,
            to: Pose::new(Vec3::new(x, y, z), UnitVec3::Z),
            hint: vec![],
        })
    }

    /// A housing 20 mm wide in x and y, its top at 10.
    fn body() -> KeepOut {
        KeepOut {
            name: "the rotary unit's body".into(),
            bounds: Aabb3 {
                min: Vec3::new(-70.0, -20.0, -50.0),
                max: Vec3::new(-50.0, 20.0, 10.0),
            },
        }
    }

    /// A rapid across above the body's top passes; one at its height, beside it within the tool's
    /// radius, or a descent onto it is refused at the pointer, naming the body.
    #[test]
    fn rapids_into_a_keep_out_are_refused() {
        let at = "/setups/0/clearance/cylinder/safe_r";
        let over = [rapid(0.0, 0.0, 30.0), rapid(-100.0, 0.0, 30.0)];
        assert!(check_keep_outs(&over, Vec3::new(0.0, 0.0, 30.0), &[body()], 3.0, at).is_ok());
        for (from, items, why) in [
            (
                Vec3::new(0.0, 0.0, 5.0),
                vec![rapid(-100.0, 0.0, 5.0)],
                "across at its height",
            ),
            (
                Vec3::new(0.0, 22.5, 5.0),
                vec![rapid(-100.0, 22.5, 5.0)],
                "beside it within the radius",
            ),
            (
                Vec3::new(0.0, 0.0, 30.0),
                vec![rapid(-60.0, 0.0, 30.0), rapid(-60.0, 0.0, 5.0)],
                "down onto it",
            ),
        ] {
            let e = check_keep_outs(&items, from, &[body()], 3.0, at).expect_err(why);
            assert_eq!(
                (e.code, e.pointer.as_str()),
                (code::INVALID_VALUE, at),
                "{why}"
            );
            assert!(e.message.contains("rotary unit's body"), "{}", e.message);
            // Across, a higher surface helps; down beside it, only a toolpath kept away.
            let across = items.len() == 1;
            assert_eq!(
                e.message.contains("raise the clearance surface"),
                across,
                "{why}: {}",
                e.message
            );
        }
        // Beside it beyond the radius, and no keep-outs at all.
        assert!(
            check_keep_outs(
                &[rapid(-100.0, 23.5, 5.0)],
                Vec3::new(0.0, 23.5, 5.0),
                &[body()],
                3.0,
                at
            )
            .is_ok()
        );
        assert!(check_keep_outs(&[rapid(-60.0, 0.0, 0.0)], Vec3::ZERO, &[], 3.0, at).is_ok());
    }

    /// A box the tool would only touch is still refused: a rapid passing exactly one radius
    /// beside it, one ending exactly one radius short of it, and one across exactly at its top.
    #[test]
    fn a_keep_out_touched_at_its_edge_is_refused() {
        let at = "/setups/0/clearance/plane/safe_z";
        for (from, to, why) in [
            (
                Vec3::new(0.0, 23.0, 5.0),
                rapid(-100.0, 23.0, 5.0),
                "beside it",
            ),
            (Vec3::new(0.0, 0.0, 5.0), rapid(-47.0, 0.0, 5.0), "up to it"),
            (
                Vec3::new(0.0, 0.0, 10.0),
                rapid(-100.0, 0.0, 10.0),
                "at its top",
            ),
        ] {
            let e = check_keep_outs(&[to], from, &[body()], 3.0, at).expect_err(why);
            assert_eq!(e.pointer, at, "{why}");
        }
        // A hair beyond each edge passes.
        for (from, to) in [
            (Vec3::new(0.0, 23.001, 5.0), rapid(-100.0, 23.001, 5.0)),
            (Vec3::new(0.0, 0.0, 5.0), rapid(-46.999, 0.0, 5.0)),
            (Vec3::new(0.0, 0.0, 10.001), rapid(-100.0, 0.0, 10.001)),
        ] {
            assert!(check_keep_outs(&[to], from, &[body()], 3.0, at).is_ok());
        }
    }
}
