//! Linking a laser's chains (M5.13): the beam's focus between the chains of a laser operation.
//!
//! A laser chain gives a power for each of its moves (`pathcraft_strategy::Chain::power`). Each
//! becomes a beam move (`MoveKind::Beam`) at that power: at the operation's cut feed, or at its
//! plunge feed where it moves the focus along the axis alone (a focus step between passes).
//!
//! **Travel (D161, architecture §3 "Rapid policy").** Between the chains the focus goes along
//! the axis to the highest focus height on its way, across at that height and along the axis
//! to the next chain's start, all by rapids: each moves along Z or across at one height, never
//! both. That height is the highest of the two ends and of the tops of everything the head
//! must clear (`LaserLinkParams::clear`: the stock, the parts and the fixtures) whose box meets
//! the rapid's dog-leg box grown by the spot's radius. The head, `focus_distance` above the
//! focus, so stays at least that far above all of them under the rapid, which the oracle
//! checks on every rapid (oracle.md §2b step 4). The first move of an operation leaves from
//! where the one before it ended (the clearance height at the setup's start), and the last
//! chain's end goes up to `safe_z`. A rapid never burns: the IR has no power on it, and the
//! post darkens the beam before every rapid (`pathcraft_post`, laser output). A laser cuts
//! nothing the strategies model, so a descent needs no standoff above material and no entry.
//!
//! Beam feeds are never lowered to the machine's limits as a cutter's are ([`crate::limit_feeds`]):
//! with dynamic power (M4) the controller scales the power to the actual speed against the
//! *programmed* feed, so a programmed feed written lower burns more per length. A beam move
//! above a limit is [`beam_over_limit`]'s to find and the caller's error.

use crate::FeedLimits;
use crate::Linked;
use crate::feed;
use crate::mv;
use crate::ordered;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use pathcraft_strategy::Bend;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::Toolpath;
use pathcraft_strategy::code;

/// What linking a laser operation needs besides the toolpath.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserLinkParams {
    /// JSON pointer of the operation (for errors).
    pub op_pointer: String,
    pub safe_z: f64,
    /// The feed of the burning moves (mm/min): the operation's cut feed.
    pub cut: f64,
    /// The feed of focus steps along the axis (mm/min): the operation's plunge feed.
    pub plunge: f64,
    /// What the head must clear on a rapid (D161), as boxes in the workpiece frame: the
    /// stock, the parts and the fixtures. A rapid across runs no lower than the top of each
    /// one its dog-leg box (grown by `spot_r`) meets.
    pub clear: Vec<Aabb3>,
    /// The spot's radius (mm): the head's column is as wide (oracle.md §2b step 4).
    pub spot_r: f64,
}

/// The focus height a rapid from `a` to `b` crosses at (D161): the higher end, raised to the
/// top of every box of `clear` that meets the XY box of `a` and `b` grown by `r`.
fn travel_z(a: Vec3, b: Vec3, r: f64, clear: &[Aabb3]) -> f64 {
    let (x0, x1) = (a.x.min(b.x) - r, a.x.max(b.x) + r);
    let (y0, y1) = (a.y.min(b.y) - r, a.y.max(b.y) + r);
    clear
        .iter()
        .filter(|c| c.min.x <= x1 && c.max.x >= x0 && c.min.y <= y1 && c.max.y >= y0)
        .map(|c| c.max.z)
        .fold(a.z.max(b.z), f64::max)
}

/// Links a laser's `toolpath` starting from `from` (on the tool axis +Z, at or below `safe_z`).
/// Every chain must be a laser's (`Chain::is_laser`); a cutter's chain is an error here.
pub fn link_laser(
    toolpath: &Toolpath,
    p: &LaserLinkParams,
    from: Pose,
) -> Result<Linked, StrategyError> {
    let op = p.op_pointer.as_str();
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
    for (name, f) in [("cut", p.cut), ("plunge", p.plunge)] {
        if !(f.is_finite() && f > 0.0) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/feeds/{name}"),
                format!("must be above 0 mm/min, is {f}"),
            ));
        }
    }
    let finite = |b: &Aabb3| [b.min, b.max].iter().all(|v| v.is_finite());
    if !(p.spot_r.is_finite() && p.spot_r >= 0.0) || !p.clear.iter().all(finite) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            op,
            format!(
                "the head's travel needs a finite spot radius and finite boxes to clear (spot \
                 radius {})",
                p.spot_r
            ),
        ));
    }
    let safe = p.safe_z;
    let rapid = |q: Vec3| mv(MoveKind::Rapid, q);
    let mut items = Vec::new();
    let mut at = from.p;
    for i in ordered(toolpath, from.p) {
        // `ordered` returns every chain's index once; one it lacks is never skipped.
        let Some(chain) = toolpath.chains.get(i) else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!("no chain {i} in a toolpath of {}", toolpath.chains.len()),
            ));
        };
        if !chain.bends_fit() || !chain.power_fits() || !chain.is_laser() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!(
                    "a laser chain of {} points has {} bends and {} beam powers (one of each, \
                     the powers from 0 to 1, per move expected)",
                    chain.points.len(),
                    chain.bends.len(),
                    chain.power.len()
                ),
            ));
        }
        let Some((&start, _)) = chain.points.split_first() else {
            continue;
        };
        if start.z >= safe {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!(
                    "a laser chain starts at Z {}, at or above the clearance height {safe}",
                    start.z
                ),
            ));
        }
        // Along the axis to the highest focus height on the way, across at it, along the axis
        // to the focus: rapids, the beam off (D161).
        let across = travel_z(at, start, p.spot_r, &p.clear);
        if at.z < across {
            at = Vec3::new(at.x, at.y, across);
            items.push(rapid(at));
        }
        if at.x != start.x || at.y != start.y {
            at = Vec3::new(start.x, start.y, at.z);
            items.push(rapid(at));
        }
        if at != start {
            at = start;
            items.push(rapid(at));
        }
        for (k, (&power, pair)) in chain.power.iter().zip(chain.points.windows(2)).enumerate() {
            let [a, b] = pair else { continue };
            let focus_step = a.x == b.x && a.y == b.y;
            let f = if focus_step { p.plunge } else { p.cut };
            let shape = match chain.bend(k) {
                Bend::Straight => Shape::Line,
                Bend::Arc { center, ccw } => Shape::Arc {
                    center,
                    normal: toolpath.axis,
                    ccw,
                    turns: 0,
                },
            };
            items.push(Item::Move(Move {
                kind: MoveKind::Beam { f, power },
                shape,
                to: Pose::new(*b, UnitVec3::Z),
                hint: vec![],
            }));
            at = *b;
        }
    }
    if at.z < safe {
        at = Vec3::new(at.x, at.y, safe);
        items.push(rapid(at));
    }
    Ok(Linked {
        items,
        end: Pose::new(at, UnitVec3::Z),
        diagnostics: Vec::new(),
    })
}

/// The first beam move of `items` (starting from `from`) whose feed is above what the machine's
/// limits allow along it: where it ends, its feed, the most allowed and the limit that sets it.
/// Beam feeds are never lowered (module note).
pub fn beam_over_limit(
    items: &[Item],
    from: Vec3,
    limits: &FeedLimits,
) -> Option<(Vec3, f64, f64, String)> {
    let mut at = from;
    for item in items {
        let Item::Move(m) = item else { continue };
        let to = m.to.p;
        if let MoveKind::Beam { f, .. } = m.kind
            && let Some((allowed, by)) = feed::allowed_feed(at, to, &m.shape, limits)
            && f > allowed
        {
            return Some((to, f, allowed, by));
        }
        at = to;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_strategy::Chain;

    fn chain(points: &[(f64, f64, f64)], power: &[f64], bends: Vec<Bend>) -> Chain {
        let points: Vec<Vec3> = points.iter().map(|&(x, y, z)| Vec3::new(x, y, z)).collect();
        let bends = if bends.is_empty() {
            vec![Bend::Straight; points.len() - 1]
        } else {
            bends
        };
        Chain {
            points,
            bends,
            material_top: 0.0,
            enters_material: false,
            dwell: None,
            group: 0,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: power.to_vec(),
        }
    }

    #[test]
    fn the_strategys_rounding_bound_is_the_feed_checks() {
        // A projected laser line keeps its Z moves within the feed check (M5.15).
        assert_eq!(
            pathcraft_strategy::laser::projected::ROUND,
            crate::feed::ROUND
        );
    }

    fn params() -> LaserLinkParams {
        LaserLinkParams {
            op_pointer: "/setups/0/operations/0".into(),
            safe_z: 5.0,
            cut: 1500.0,
            plunge: 300.0,
            clear: Vec::new(),
            spot_r: 0.1,
        }
    }

    fn toolpath(chains: Vec<Chain>) -> Toolpath {
        Toolpath {
            axis: UnitVec3::Z,
            chains,
            reorder: false,
            links: Vec::new(),
        }
    }

    /// A move as (rapid?, target, (feed, power) of a beam move).
    type Seen = (bool, (f64, f64, f64), Option<(f64, f64)>);

    /// Each item as [`Seen`].
    fn moves(items: &[Item]) -> Vec<Seen> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Move(m) => Some((
                    m.kind == MoveKind::Rapid,
                    (m.to.p.x, m.to.p.y, m.to.p.z),
                    match m.kind {
                        MoveKind::Beam { f, power } => Some((f, power)),
                        _ => None,
                    },
                )),
                _ => None,
            })
            .collect()
    }

    /// Two chains with the focus at 0 (a burn with overscan, then a burn, a focus step and a
    /// burn lower).
    fn two_chains() -> Toolpath {
        toolpath(vec![
            chain(
                &[(1.0, 1.0, 0.0), (5.0, 1.0, 0.0), (6.0, 1.0, 0.0)],
                &[0.5, 0.0],
                vec![],
            ),
            chain(
                &[
                    (10.0, 0.0, 0.0),
                    (12.0, 0.0, 0.0),
                    (12.0, 0.0, -1.0),
                    (10.0, 0.0, -1.0),
                ],
                &[0.9, 0.0, 0.9],
                vec![],
            ),
        ])
    }

    /// The chains are burnt between rapids across at the highest focus height on the way
    /// (D161): from the setup's start at the clearance height across and down to the first;
    /// from the first chain's end across at the focus height to the second (nothing to clear
    /// rises above it); up to the clearance height after the last.
    #[test]
    fn chains_are_burnt_between_rapids_at_the_highest_focus_height_on_the_way() {
        let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
        let mut p = params();
        // The stock, its top at the focus height.
        p.clear = vec![Aabb3 {
            min: Vec3::new(-1.0, -1.0, -5.0),
            max: Vec3::new(20.0, 20.0, 0.0),
        }];
        let l = link_laser(&two_chains(), &p, start).unwrap();
        assert_eq!(
            moves(&l.items),
            vec![
                (true, (1.0, 1.0, 5.0), None),
                (true, (1.0, 1.0, 0.0), None),
                (false, (5.0, 1.0, 0.0), Some((1500.0, 0.5))),
                (false, (6.0, 1.0, 0.0), Some((1500.0, 0.0))),
                (true, (10.0, 0.0, 0.0), None),
                (false, (12.0, 0.0, 0.0), Some((1500.0, 0.9))),
                (false, (12.0, 0.0, -1.0), Some((300.0, 0.0))),
                (false, (10.0, 0.0, -1.0), Some((1500.0, 0.9))),
                (true, (10.0, 0.0, 5.0), None),
            ]
        );
        assert_eq!(l.end.p, Vec3::new(10.0, 0.0, 5.0));
        // An arc keeps its shape.
        let tp = toolpath(vec![chain(
            &[(5.0, 0.0, 0.0), (-5.0, 0.0, 0.0)],
            &[0.4],
            vec![Bend::Arc {
                center: Vec3::new(0.0, 0.0, 0.0),
                ccw: true,
            }],
        )]);
        let l = link_laser(&tp, &params(), start).unwrap();
        let arcs = l
            .items
            .iter()
            .filter(|i| matches!(i, Item::Move(m) if matches!(m.shape, Shape::Arc { .. })))
            .count();
        assert_eq!(arcs, 1);
    }

    /// What rises above the focus height under a rapid's dog-leg box, grown by the spot's
    /// radius, lifts the rapid to its top: a clamp between the chains, one just beside the way
    /// (within the spot's radius), one farther; each rapid along Z or across, never both.
    #[test]
    fn a_rapid_crosses_at_the_top_of_what_stands_under_it() {
        let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
        let clamp = |x0: f64, x1: f64, y0: f64, top: f64| Aabb3 {
            min: Vec3::new(x0, y0, -5.0),
            max: Vec3::new(x1, y0 + 2.0, top),
        };
        let between = |p: &LaserLinkParams| {
            let l = link_laser(&two_chains(), p, start).unwrap();
            let m = moves(&l.items);
            // The moves from the first chain's end (6, 1, 0) to the second's start.
            m[4..m.len() - 4].to_vec()
        };
        let mut p = params();
        p.clear = vec![clamp(7.0, 8.0, -1.0, 3.0)];
        assert_eq!(
            between(&p),
            vec![
                (true, (6.0, 1.0, 3.0), None),
                (true, (10.0, 0.0, 3.0), None),
                (true, (10.0, 0.0, 0.0), None),
            ]
        );
        // Within the spot's radius of the box (y from -2.05 to -0.05; the way's box from y 0).
        p.clear = vec![clamp(7.0, 8.0, -2.05, 2.0)];
        assert_eq!(between(&p)[1], (true, (10.0, 0.0, 2.0), None));
        // Farther: across at the focus height.
        p.clear = vec![clamp(7.0, 8.0, -2.5, 2.0)];
        assert_eq!(between(&p), vec![(true, (10.0, 0.0, 0.0), None)]);
        // A box with a non-finite corner is an error, never left out.
        p.clear = vec![clamp(7.0, 8.0, -1.0, f64::NAN)];
        assert_eq!(
            link_laser(&two_chains(), &p, start).unwrap_err().code,
            code::INVALID_VALUE
        );
    }

    /// A focus on a surface: the rapid from a low chain end to a higher start crosses at the
    /// higher end, and from a high end to a lower start too (the highest focus height on the
    /// way), then goes down along the axis.
    #[test]
    fn a_rapid_crosses_at_the_higher_focus_of_its_ends() {
        let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
        let tp = toolpath(vec![
            chain(&[(0.0, 0.0, 1.0), (1.0, 0.0, 1.0)], &[0.5], vec![]),
            chain(&[(3.0, 0.0, 2.5), (4.0, 0.0, 2.5)], &[0.5], vec![]),
            chain(&[(6.0, 0.0, 1.5), (7.0, 0.0, 1.5)], &[0.5], vec![]),
        ]);
        let l = link_laser(&tp, &params(), start).unwrap();
        let rapids: Vec<(f64, f64, f64)> = moves(&l.items)
            .into_iter()
            .filter(|m| m.0)
            .map(|m| m.1)
            .collect();
        assert_eq!(
            rapids,
            vec![
                (0.0, 0.0, 1.0),
                (1.0, 0.0, 2.5),
                (3.0, 0.0, 2.5),
                (6.0, 0.0, 2.5),
                (6.0, 0.0, 1.5),
                (7.0, 0.0, 5.0),
            ]
        );
    }

    #[test]
    fn a_cutters_chain_or_one_above_the_clearance_is_an_error() {
        let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
        let cutter = toolpath(vec![chain(
            &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)],
            &[],
            vec![],
        )]);
        assert_eq!(
            link_laser(&cutter, &params(), start).unwrap_err().code,
            code::INVALID_VALUE
        );
        let high = toolpath(vec![chain(
            &[(0.0, 0.0, 6.0), (1.0, 0.0, 6.0)],
            &[0.5],
            vec![],
        )]);
        assert_eq!(
            link_laser(&high, &params(), start).unwrap_err().code,
            code::INVALID_VALUE
        );
        let mut p = params();
        p.cut = 0.0;
        let ok = toolpath(vec![chain(
            &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)],
            &[0.5],
            vec![],
        )]);
        assert_eq!(
            link_laser(&ok, &p, start).unwrap_err().pointer,
            "/setups/0/operations/0/feeds/cut"
        );
    }

    #[test]
    fn a_beam_move_above_a_limit_is_found_never_lowered() {
        let limits = FeedLimits {
            axes: vec![
                ("X".into(), Vec3::new(1.0, 0.0, 0.0), 3000.0),
                ("Y".into(), Vec3::new(0.0, 1.0, 0.0), 3000.0),
                ("Z".into(), Vec3::new(0.0, 0.0, 1.0), 800.0),
            ],
            max_plunge: 500.0,
            max_cut: 2500.0,
            feed_steps: 10.0,
        };
        let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
        let tp = toolpath(vec![chain(
            &[(0.0, 0.0, 0.0), (10.0, 0.0, 0.0), (10.0, 0.0, -1.0)],
            &[0.5, 0.0],
            vec![],
        )]);
        let mut items = link_laser(&tp, &params(), start).unwrap().items;
        assert_eq!(beam_over_limit(&items, start.p, &limits), None);
        let mut p = params();
        p.cut = 2600.0;
        items = link_laser(&tp, &p, start).unwrap().items;
        let (at, f, allowed, by) = beam_over_limit(&items, start.p, &limits).unwrap();
        assert_eq!((at, f), (Vec3::new(10.0, 0.0, 0.0), 2600.0));
        assert_eq!((allowed, by.as_str()), (2500.0, "max_cut"));
        // limit_feeds leaves it as it is.
        let before = items.clone();
        let lowered = crate::limit_feeds(&mut items, start.p, &limits);
        assert_eq!((lowered.moves, items), (0, before));
    }
}
