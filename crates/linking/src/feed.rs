//! Feeds within the machine's limits, move by move (architecture §3, "Feeds of 3D chains").
//!
//! Linking feeds a chain's moves at the operation's cut feed, and a 3D chain moves steeply:
//! along a raster pass up a wall, the Z axis can be asked for more than its `max_feed`, and
//! down the axis (a lift over a wall) for more than the machine's `max_plunge`. Each would be an
//! error at the oracle or the post. The machine itself would only run slower: a controller
//! scales a move's feed down until every axis is within its rate. So linking does that,
//! explicitly and before the post, and says so: [`limit_feeds`] lowers the feed of each move
//! whose axis components would exceed an axis's `max_feed`, of each descent along the axis
//! above `max_plunge`, and of each move above `max_cut`, to the most the limits allow, and
//! reports how many moves it lowered and where the first one ends (the engine turns that into an
//! info, golden rule 2). Job validation keeps the operation's own feeds within `max_cut` and
//! `max_plunge`; a chain's feed scale (feed modulation) can ask for more, and
//! is capped here like any other feed. A lower feed is never less safe: the oracle
//! still checks every written feed against every limit, and the post every descent and cut.
//!
//! Source: the per-axis velocity of a straight move is the feed times the axis's share of the
//! move's length (elementary kinematics; the oracle checks the same quantity, oracle.md §2 step
//! 2). The post rounds coordinates, which changes a short move's shares, so the shares here are
//! bounded over every rounding the posts can make ([`ROUND`]). The post rounds a feed to the
//! nearest step of its resolution (D25), so a lowered feed is the largest one the post writes
//! exactly that does not exceed the allowed feed ([`FeedLimits::feed_steps`]): a feed limited
//! to 800 mm/min is written as F800, never above it.

use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;

/// How far (mm) a post's rounding moves a coordinate at most: half a unit of the coarsest
/// output (inch at 4 decimals, 0.00254 mm), with room to spare.
pub const ROUND: f64 = 0.0013;

/// The machine's feed limits in the workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedLimits {
    /// Each linear axis: its name, its direction in the workpiece frame (a unit vector) and its
    /// `max_feed` (mm/min). In 3-axis work these are the machine's axes; a rotated workpiece
    /// frame (M6) turns the directions with it.
    pub axes: Vec<(String, Vec3, f64)>,
    /// The fastest descent along the tool axis (mm/min), the machine's `max_plunge`.
    pub max_plunge: f64,
    /// The fastest feed of any other move (mm/min), the machine's `max_cut`.
    pub max_cut: f64,
    /// The steps of the post's feed resolution per 1 mm/min: 10 for mm/min at one decimal,
    /// 100 / 25.4 for in/min at two. A lowered feed is a whole number of steps; a value that is
    /// not finite and positive leaves it unrounded.
    pub feed_steps: f64,
}

impl FeedLimits {
    /// The largest feed (mm/min) the post writes exactly that is at most `allowed`, and at
    /// least one step. A division, not a multiplication by the step, so 8000 steps of 0.1 are
    /// 800 exactly.
    pub(crate) fn written_at_most(&self, allowed: f64) -> f64 {
        let q = self.feed_steps;
        if !q.is_finite() || q <= 0.0 {
            return allowed;
        }
        let n = (allowed * q + 1e-9).floor().max(1.0);
        n / q
    }
}

/// What [`limit_feeds`] changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Limited {
    /// Moves whose feed was lowered.
    pub moves: usize,
    /// The lowest feed written instead, and the feed asked for there.
    pub slowest: Option<(f64, f64)>,
    /// The limits that lowered a feed: axis names, `max_plunge` and `max_cut`.
    pub by: Vec<String>,
    /// Where the first lowered move ends.
    pub first: Option<Vec3>,
}

/// Lowers the feed of every feed move in `items` (starting from `from`) that would exceed a
/// limit, to the most the limits allow that the post writes exactly; see the module note.
pub fn limit_feeds(items: &mut [Item], from: Vec3, limits: &FeedLimits) -> Limited {
    let mut out = Limited::default();
    let mut at = from;
    for item in items.iter_mut() {
        let Item::Move(mv) = item else { continue };
        let to = mv.to.p;
        // A laser's beam moves are not lowered here: with dynamic power a lower programmed
        // feed burns more per length (`laser`, module note; `beam_over_limit` finds them).
        let feed = match mv.kind {
            MoveKind::Feed { f, class } => Some((f, class)),
            MoveKind::Rapid | MoveKind::Beam { .. } => None,
        };
        if let Some((f, class)) = feed
            && let Some((allowed, by)) = allowed(at, to, &mv.shape, limits)
            && f > allowed
        {
            let lowered = limits.written_at_most(allowed);
            if lowered < f {
                mv.kind = MoveKind::Feed { f: lowered, class };
                out.moves += 1;
                out.first.get_or_insert(to);
                if out.slowest.is_none_or(|(s, _)| lowered < s) {
                    out.slowest = Some((lowered, f));
                }
                if !out.by.contains(&by) {
                    out.by.push(by);
                }
            }
        }
        at = to;
    }
    out
}

/// The fastest feed the move from `a` to `b` may run at, and the limit that sets it; `None`
/// for a move of no length. The limit [`limit_feeds`] lowers a feed to, less its rounding.
pub fn allowed_feed(a: Vec3, b: Vec3, shape: &Shape, limits: &FeedLimits) -> Option<(f64, String)> {
    allowed(a, b, shape, limits)
}

/// See [`allowed_feed`].
fn allowed(a: Vec3, b: Vec3, shape: &Shape, limits: &FeedLimits) -> Option<(f64, String)> {
    let d = b - a;
    // The move's length and the largest length of each coordinate's part of it, through the
    // move (an arc's plane parts reach their full arc length: its tangent turns through them).
    let (len, parts) = match *shape {
        Shape::Line => (d.length(), [d.x.abs(), d.y.abs(), d.z.abs()]),
        Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            // The arc's length in its plane (the sweep as the post and the oracle read it: a
            // start and end that coincide in the plane are a full turn) and along its normal.
            let n = normal.get();
            let flat = |v: Vec3| v - n * v.dot(n);
            let (u, e) = (flat(a - center), flat(b - center));
            let tau = 2.0 * pathcraft_geom::m::PI;
            let ang = pathcraft_geom::m::atan2(n.dot(u.cross(e)), u.dot(e));
            let sweep = if (e - u).length() <= 1e-9 {
                tau
            } else {
                let s = (if ccw { ang } else { -ang }).rem_euclid(tau);
                if s <= 0.0 { tau } else { s }
            } + f64::from(turns) * tau;
            // The radius may change along a helix as the post writes it: the larger one.
            let along = sweep * u.length().max(e.length());
            let h = d.dot(n).abs();
            let len = (along * along + h * h).sqrt();
            // A coordinate's part is at most the plane's length times its share of the plane
            // plus the rise times its share of the normal.
            let part = |c: f64| along * (1.0 - c * c).max(0.0).sqrt() + h * c.abs();
            (len, [part(n.x), part(n.y), part(n.z)])
        }
    };
    if len.is_nan() || len <= 0.0 {
        return None;
    }
    // A coordinate that does not change is written unchanged; one that does may be written
    // ROUND further at each end. The written length is at least the length less that much on
    // every coordinate.
    let parts_w = parts.map(|p| if p > 0.0 { p + 2.0 * ROUND } else { 0.0 });
    let changing = parts.iter().filter(|&&p| p > 0.0).count();
    let len_w = if changing <= 1 {
        // Along one coordinate: the written move is along it too, its share exactly 1.
        f64::INFINITY
    } else {
        len - 2.0 * ROUND * 3f64.sqrt()
    };
    let mut best: Option<(f64, String)> = None;
    for (name, dir, max_feed) in &limits.axes {
        let comp = parts_w[0] * dir.x.abs() + parts_w[1] * dir.y.abs() + parts_w[2] * dir.z.abs();
        if comp <= 0.0 {
            continue;
        }
        let share = if changing <= 1 {
            // The share of a move along one coordinate in a direction along that coordinate.
            (parts[0] * dir.x.abs() + parts[1] * dir.y.abs() + parts[2] * dir.z.abs()) / len
        } else if len_w > 0.0 {
            (comp / len_w).min(1.0)
        } else {
            1.0
        };
        if share <= 0.0 {
            continue;
        }
        let f = max_feed / share;
        if best.as_ref().is_none_or(|(b, _)| f < *b) {
            best = Some((f, name.clone()));
        }
    }
    // A descent along the axis is a plunge (the post's rule: X and Y unchanged), checked
    // against `max_plunge`; every other move against `max_cut`.
    let plunge = matches!(shape, Shape::Line) && d.x == 0.0 && d.y == 0.0 && d.z < 0.0;
    let (cap, name) = if plunge {
        (limits.max_plunge, "max_plunge")
    } else {
        (limits.max_cut, "max_cut")
    };
    if best.as_ref().is_none_or(|(b, _)| cap < *b) {
        best = Some((cap, name.to_owned()));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Pose;
    use pathcraft_geom::UnitVec3;
    use pathcraft_ir::FeedClass;
    use pathcraft_ir::Move;

    fn limits() -> FeedLimits {
        FeedLimits {
            axes: vec![
                ("X".into(), Vec3::new(1.0, 0.0, 0.0), 5000.0),
                ("Y".into(), Vec3::new(0.0, 1.0, 0.0), 5000.0),
                ("Z".into(), Vec3::new(0.0, 0.0, 1.0), 1000.0),
            ],
            max_plunge: 800.0,
            max_cut: 4000.0,
            feed_steps: 10.0,
        }
    }

    fn feed(f: f64, to: Vec3) -> Item {
        Item::Move(Move {
            kind: MoveKind::Feed {
                f,
                class: FeedClass::Cut,
            },
            shape: Shape::Line,
            to: Pose::new(to, UnitVec3::Z),
            hint: vec![],
        })
    }

    fn f_of(i: &Item) -> f64 {
        match i {
            Item::Move(Move {
                kind: MoveKind::Feed { f, .. },
                ..
            }) => *f,
            _ => f64::NAN,
        }
    }

    #[test]
    fn steep_moves_and_plunges_are_slowed_to_the_limits_and_nothing_else() {
        let o = Vec3::ZERO;
        let mut items = vec![
            // Level: within every limit.
            feed(2000.0, Vec3::new(10.0, 0.0, 0.0)),
            // 60° up: Z share sin 60° = 0.866, so 2000 asks 1732 of Z (max 1000).
            feed(2000.0, Vec3::new(15.0, 0.0, 5.0 * 3f64.sqrt())),
            // Straight down: the plunge limit (800), below Z's 1000.
            feed(2000.0, Vec3::new(15.0, 0.0, 0.0)),
            // Straight up at the Z limit exactly: unchanged.
            feed(1000.0, Vec3::new(15.0, 0.0, 5.0)),
            // A rapid is never touched.
            Item::Move(Move {
                kind: MoveKind::Rapid,
                shape: Shape::Line,
                to: Pose::new(Vec3::new(0.0, 0.0, 20.0), UnitVec3::Z),
                hint: vec![],
            }),
        ];
        let got = limit_feeds(&mut items, o, &limits());
        assert_eq!(f_of(&items[0]), 2000.0);
        let steep = f_of(&items[1]);
        // The written move, rounded at either end, stays within the Z limit.
        let exact = 1000.0 / (3f64.sqrt() / 2.0);
        assert!(steep < exact && steep > exact - 1.0, "{steep} vs {exact}");
        assert_eq!(f_of(&items[2]), 800.0);
        assert_eq!(f_of(&items[3]), 1000.0);
        assert_eq!(got.moves, 2);
        assert_eq!(got.slowest, Some((800.0, 2000.0)));
        assert_eq!(got.by, vec!["Z".to_owned(), "max_plunge".to_owned()]);
    }

    #[test]
    fn feeds_above_max_cut_are_capped_and_the_first_is_located() {
        let mut items = vec![
            // At max_cut exactly: unchanged.
            feed(4000.0, Vec3::new(10.0, 0.0, 0.0)),
            // A scaled feed above max_cut (and within X's 5000): capped.
            feed(4500.0, Vec3::new(20.0, 0.0, 0.0)),
            feed(1000.0, Vec3::new(20.0, 5.0, 0.0)),
            // Above both max_cut and Y's 5000: max_cut is the lower limit.
            feed(6000.0, Vec3::new(20.0, 30.0, 0.0)),
        ];
        let got = limit_feeds(&mut items, Vec3::ZERO, &limits());
        assert_eq!(f_of(&items[0]), 4000.0);
        assert_eq!(f_of(&items[1]), 4000.0);
        assert_eq!(f_of(&items[2]), 1000.0);
        assert_eq!(f_of(&items[3]), 4000.0);
        assert_eq!(got.moves, 2);
        assert_eq!(got.first, Some(Vec3::new(20.0, 0.0, 0.0)));
        assert_eq!(got.by, vec!["max_cut".to_owned()]);
        assert_eq!(got.slowest, Some((4000.0, 4500.0)));
        // Nothing lowered: no location.
        let mut calm = vec![feed(4000.0, Vec3::new(10.0, 0.0, 0.0))];
        assert_eq!(
            limit_feeds(&mut calm, Vec3::ZERO, &limits()),
            Limited::default()
        );
    }

    #[test]
    fn a_short_move_is_bounded_over_every_rounding() {
        // 0.002 mm across and 0.002 mm up: rounded, its Z share can reach 1.
        let mut items = vec![feed(3000.0, Vec3::new(0.002, 0.0, 0.002))];
        limit_feeds(&mut items, Vec3::ZERO, &limits());
        assert!(f_of(&items[0]) <= 1000.0);
        // Every rounding of both ends to 0.001 mm keeps the Z component within its limit.
        let f = f_of(&items[0]);
        for (ax, az, bx, bz) in [
            (0.0, 0.0, 0.002, 0.003),
            (0.0, 0.001, 0.001, 0.003),
            (0.0, 0.0, 0.001, 0.003),
        ] {
            let (dx, dz): (f64, f64) = (bx - ax, bz - az);
            let share = dz.abs() / (dx * dx + dz * dz).sqrt();
            assert!(f * share <= 1000.0, "{}", f * share);
        }
    }

    #[test]
    fn a_lowered_feed_is_written_exactly_and_never_above_the_limit() {
        let plunge = |l: &FeedLimits| {
            let mut items = vec![feed(2000.0, Vec3::new(0.0, 0.0, -5.0))];
            limit_feeds(&mut items, Vec3::ZERO, l);
            f_of(&items[0])
        };
        // mm/min at one decimal: the limit itself, written F800.
        assert_eq!(plunge(&limits()), 800.0);
        // in/min at two decimals: 31.49 in/min, the largest written value within 800 mm/min.
        let inch = FeedLimits {
            feed_steps: 100.0 / 25.4,
            ..limits()
        };
        let f = plunge(&inch);
        assert!((f / 25.4 - 31.49).abs() < 1e-9, "{}", f / 25.4);
        assert!(f <= 800.0);
        // As the post writes it, in/min at two decimals, it is still within the limit.
        let written = (f / 25.4 * 100.0).round() / 100.0;
        assert!(written * 25.4 <= 800.0, "{written}");
        // A limit between two written values: the lower one.
        let between = FeedLimits {
            max_plunge: 799.96,
            ..limits()
        };
        assert_eq!(plunge(&between), 799.9);
        // No resolution: the allowed feed itself.
        let free = FeedLimits {
            feed_steps: f64::NAN,
            ..limits()
        };
        assert_eq!(plunge(&free), 800.0);
    }
}
