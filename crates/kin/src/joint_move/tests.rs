use super::*;
use crate::Joint;
use crate::Range;
use crate::fk;
use crate::ik;
use crate::unwrap;
use pathcraft_geom::UnitVec3;

fn linear(name: &str, dir: Vec3) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    }
}

fn rotary(name: &str, dir: Vec3, pivot: Vec3, range: Range) -> Joint {
    Joint {
        name: name.into(),
        dir: UnitVec3::new(dir).unwrap(),
        kind: JointKind::Rotary { pivot, range },
        max_feed: 7200.0,
        max_accel: 3600.0,
    }
}

fn xyz() -> Vec<Joint> {
    vec![
        linear("X", Vec3::new(1.0, 0.0, 0.0)),
        linear("Y", Vec3::new(0.0, 1.0, 0.0)),
        linear("Z", Vec3::new(0.0, 0.0, 1.0)),
    ]
}

/// X, Y, Z and one part-side rotary joint `A` of direction `dir` through `pivot`.
fn one_rotary(dir: Vec3, pivot: Vec3) -> Chain {
    let mut j = xyz();
    j.push(rotary("A", dir, pivot, Range::Continuous));
    Chain::new(j, &["A"], &["X", "Y", "Z"]).unwrap()
}

/// The chains the bound is tested on: a 4th axis along X through the origin (D63) and one off
/// it, one along -Y, and an oblique one.
fn chains() -> Vec<Chain> {
    vec![
        one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO),
        one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 10.0, -5.0)),
        one_rotary(Vec3::new(0.0, -1.0, 0.0), Vec3::new(3.0, 0.0, 2.0)),
        one_rotary(Vec3::new(1.0, 2.0, 2.0), Vec3::new(-4.0, 1.0, 7.0)),
    ]
}

fn deg(d: f64) -> f64 {
    d * m::PI / 180.0
}

/// A deterministic generator of numbers in [0, 1) (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

fn lerp(a: &Joints, b: &Joints, t: f64) -> Joints {
    Joints(a.0.iter().zip(&b.0).map(|(x, y)| x + (y - x) * t).collect())
}

/// The distance of `p` from the segment `a b`.
fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// Samples per move of the dense reference.
const SAMPLES: u32 = 2000;

/// The largest distance of the tip from its chord on the joint-linear move, sampled at
/// `SAMPLES + 1` points through `fk`.
fn sampled_deviation(chain: &Chain, from: &Joints, to: &Joints) -> f64 {
    let p0 = fk(chain, from).unwrap().p;
    let p1 = fk(chain, to).unwrap().p;
    (0..=SAMPLES)
        .map(|k| {
            let q = lerp(from, to, f64::from(k) / f64::from(SAMPLES));
            to_segment(fk(chain, &q).unwrap().p, p0, p1)
        })
        .fold(0.0, f64::max)
}

/// A random move of a 4th axis: linear values within ±60 mm, angles within ±3 turns, a turn of
/// up to `max_turn` radians.
fn random_move(rng: &mut Rng, max_turn: f64) -> (Joints, Joints) {
    let a0 = rng.range(-6.0 * m::PI, 6.0 * m::PI);
    let from = Joints(vec![
        rng.range(-60.0, 60.0),
        rng.range(-60.0, 60.0),
        rng.range(-60.0, 60.0),
        a0,
    ]);
    let to = Joints(vec![
        from.0[0] + rng.range(-20.0, 20.0),
        from.0[1] + rng.range(-20.0, 20.0),
        from.0[2] + rng.range(-20.0, 20.0),
        a0 + rng.range(-max_turn, max_turn),
    ]);
    (from, to)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The bound is never below the densely sampled deviation, over random moves of four chains
/// with turns up to a half turn, and the ratio of sampled to bound shows how tight it is.
#[test]
fn the_bound_holds_against_densely_sampled_paths() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut ratios = Vec::new();
    for chain in chains() {
        for _ in 0..60 {
            let (from, to) = random_move(&mut rng, m::PI);
            let bound = deviation_bound(&chain, &from, &to).unwrap();
            let sampled = sampled_deviation(&chain, &from, &to);
            assert!(
                sampled <= bound * (1.0 + 1e-9) + 1e-12,
                "sampled {sampled} above the bound {bound} for {from:?} -> {to:?}"
            );
            ratios.push(sampled / bound);
        }
    }
    let worst = ratios.iter().copied().fold(f64::INFINITY, f64::min);
    let typical = median(ratios);
    eprintln!("whole moves: sampled / bound: least {worst:.3}, median {typical:.3}");
    assert!(typical > 0.25, "median ratio {typical}");
}

/// A turn alone at radius ρ leaves its chord by the sagitta `ρ·(1 − cos(Δa/2))`: the bound is
/// within 6 % of it up to a quarter turn, and the sampled path agrees with the sagitta.
#[test]
fn a_turn_alone_is_bounded_by_its_sagitta() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    for turn in [0.1, 1.0, 10.0, 45.0, 90.0] {
        for r in [1.0, 25.0, 80.0] {
            let from = Joints(vec![5.0, 0.0, r, deg(30.0)]);
            let to = Joints(vec![5.0, 0.0, r, deg(30.0 + turn)]);
            let bound = deviation_bound(&chain, &from, &to).unwrap();
            let sagitta = r * (1.0 - m::cos(deg(turn) / 2.0));
            let sampled = sampled_deviation(&chain, &from, &to);
            assert!(sampled <= bound && sagitta <= bound * (1.0 + 1e-12));
            assert!(
                (sampled - sagitta).abs() <= 1e-9 * r,
                "{sampled} vs {sagitta}"
            );
            assert!(sagitta / bound >= 0.94, "turn {turn}: {}", sagitta / bound);
        }
    }
}

/// The ideal tool between two poses has its tip on the chord and its axis turned by the joint's
/// angle, `R(−a(t))`, as a rotary axis interpolates. Points on the side of the cutter, against
/// that ideal (`R(−a(t))·offset` from the tip's chord point), stay within the tip's bound: every
/// point of the tool is off by the tip's error.
#[test]
fn every_point_of_the_tool_deviates_by_the_tips_error() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for chain in chains() {
        let r = chain.single_part_rotary().unwrap();
        let d = chain.joints()[r].dir;
        for _ in 0..15 {
            let (from, to) = random_move(&mut rng, m::PI);
            let bound = deviation_bound(&chain, &from, &to).unwrap();
            // A point on the side of a 6 mm cutter, 4 mm above the tip (machine frame).
            let s = rng.range(0.0, 2.0 * m::PI);
            let o = Vec3::new(3.0 * m::cos(s), 3.0 * m::sin(s), 4.0);
            let side = |q: &Joints| Joints(vec![q.0[0] + o.x, q.0[1] + o.y, q.0[2] + o.z, q.0[3]]);
            let p0 = fk(&chain, &from).unwrap().p;
            let p1 = fk(&chain, &to).unwrap().p;
            for k in 0..=200 {
                let t = f64::from(k) / 200.0;
                let q = lerp(&from, &to, t);
                let ideal = p0
                    + (p1 - p0) * t
                    + pathcraft_geom::Iso3::rotation_about(d, Vec3::ZERO, -q.0[3]).vector(o);
                let real = fk(&chain, &side(&q)).unwrap().p;
                assert!(
                    (real - ideal).length() <= bound * (1.0 + 1e-9) + 1e-9,
                    "{} > {bound}",
                    (real - ideal).length()
                );
            }
        }
    }
}

/// Moves without rotary motion are straight: bound 0, one part. Travel along the joint's axis
/// adds nothing (`|Δx⊥|` = 0): the helix of a wrapped move.
#[test]
fn straight_moves_and_travel_along_the_axis() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    let from = Joints(vec![0.0, 0.0, 20.0, 1.0]);
    let to = Joints(vec![30.0, -4.0, 2.0, 1.0]);
    assert_eq!(rotary_move(&chain, &from, &to).unwrap(), None);
    assert_eq!(deviation_bound(&chain, &from, &to).unwrap(), 0.0);
    assert_eq!(split_count(&chain, &from, &to, 1e-3, 1).unwrap(), 1);
    let to = Joints(vec![30.0, 0.0, 20.0, 1.5]);
    let mv = rotary_move(&chain, &from, &to).unwrap().unwrap();
    assert_eq!(mv.joint, 3);
    assert_eq!(mv.turn, 0.5);
    assert_eq!(mv.radius, 20.0);
    assert_eq!(mv.cross_travel, 0.0);
    assert_eq!(mv.deviation_bound(), 0.25 * 20.0 / 8.0);
    let three = Chain::new(xyz(), &[], &["X", "Y", "Z"]).unwrap();
    let q = Joints(vec![1.0, 2.0, 3.0]);
    assert_eq!(
        deviation_bound(&three, &q, &Joints(vec![9.0; 3])).unwrap(),
        0.0
    );
}

/// Hand-computed: a radial plunge while turning. At the end points the tip is 10 and 20 mm from
/// the axis; the linear travel of (3, 4, 10) has 10.77 mm across the X axis.
#[test]
fn hand_computed_bound() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    let from = Joints(vec![0.0, 0.0, 10.0, 0.0]);
    let to = Joints(vec![3.0, 4.0, 20.0, 0.2]);
    let mv = rotary_move(&chain, &from, &to).unwrap().unwrap();
    let across = (16.0f64 + 100.0).sqrt();
    assert!((mv.radius - (16.0f64 + 400.0).sqrt()).abs() < 1e-12);
    assert!((mv.cross_travel - across).abs() < 1e-12);
    let want = (0.04 * mv.radius + 2.0 * 0.2 * across) / 8.0;
    assert!((mv.deviation_bound() - want).abs() < 1e-12);
    // The sign of the turn does not matter.
    let back = Joints(vec![3.0, 4.0, 20.0, -0.2]);
    let mv2 = rotary_move(&chain, &from, &back).unwrap().unwrap();
    assert_eq!(mv2.turn, -0.2);
    assert!((mv2.deviation_bound() - want).abs() < 1e-12);
}

/// The split count is the fewest equal parts whose bounds fit: every part's bound and its
/// densely sampled deviation are within the tolerance, and one part fewer would not fit. The
/// ratio of each part's sampled deviation to its bound shows the bound's tightness where the
/// post uses it.
#[test]
fn split_parts_stay_within_the_tolerance() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut ratios = Vec::new();
    let mut parts_total = 0u32;
    for chain in chains() {
        for _ in 0..12 {
            let (from, to) = random_move(&mut rng, 2.0 * m::PI);
            let tol = [0.001, 0.01, 0.1][parts_total as usize % 3];
            let n = split_count(&chain, &from, &to, tol, 100_000).unwrap();
            let mv = rotary_move(&chain, &from, &to).unwrap().unwrap();
            assert!(mv.deviation_bound() / f64::from(n * n) <= tol);
            if n > 1 {
                let fewer = f64::from(n - 1);
                assert!(
                    mv.deviation_bound() / (fewer * fewer) > tol,
                    "{n} is not the fewest"
                );
            }
            parts_total += n;
            // Sample at most 8 parts of each move: the first, the last and between.
            let picks: Vec<u32> = if n <= 8 {
                (0..n).collect()
            } else {
                (0..8).map(|j| j * (n - 1) / 7).collect()
            };
            for k in picks {
                let a = lerp(&from, &to, f64::from(k) / f64::from(n));
                let b = lerp(&from, &to, f64::from(k + 1) / f64::from(n));
                let bound = deviation_bound(&chain, &a, &b).unwrap();
                let sampled = sampled_deviation(&chain, &a, &b);
                assert!(
                    bound <= tol * (1.0 + 1e-9),
                    "part {k} of {n}: bound {bound}"
                );
                assert!(sampled <= bound * (1.0 + 1e-9) + 1e-12);
                ratios.push(sampled / bound);
            }
        }
    }
    let worst = ratios.iter().copied().fold(f64::INFINITY, f64::min);
    let typical = median(ratios);
    eprintln!(
        "parts: {parts_total} in all; sampled / bound per part: least {worst:.3}, median {typical:.3}"
    );
    assert!(typical > 0.25, "median ratio {typical}");
}

/// Huge turns and tiny tolerances are errors from a count, never a loop or an allocation.
#[test]
fn hostile_splits_are_errors() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    let from = Joints(vec![0.0, 0.0, 50.0, 0.0]);
    let to = Joints(vec![0.0, 0.0, 50.0, 1.0]);
    for tol in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MIN_POSITIVE] {
        let got = split_count(&chain, &from, &to, tol, u32::MAX);
        if tol == f64::MIN_POSITIVE {
            assert!(matches!(
                got,
                Err(KinError::TooManyParts { max: u32::MAX, .. })
            ));
        } else {
            assert!(matches!(
                got,
                Err(KinError::BadParameter {
                    name: "tolerance",
                    ..
                })
            ));
        }
    }
    assert!(matches!(
        split_count(&chain, &from, &to, 0.01, 0),
        Err(KinError::BadParameter {
            name: "max_parts",
            ..
        })
    ));
    // 1 rad at 50 mm: 6.25 mm, 25 parts at 0.01 mm.
    assert_eq!(split_count(&chain, &from, &to, 0.01, 25).unwrap(), 25);
    assert_eq!(
        split_count(&chain, &from, &to, 0.01, 24),
        Err(KinError::TooManyParts {
            needed: 25.0,
            max: 24
        })
    );
    assert_eq!(
        KinError::TooManyParts {
            needed: f64::INFINITY,
            max: 24
        }
        .to_string(),
        "the move needs more than 24 parts to stay within the tolerance"
    );
    // The most turns an angle may have: a count, then the cap.
    let far = Joints(vec![1e3, 1e3, 1e3, crate::MAX_TURNS * 2.0 * m::PI]);
    let start = Joints(vec![-1e3, -1e3, -1e3, -crate::MAX_TURNS * 2.0 * m::PI]);
    assert!(matches!(
        split_count(&chain, &start, &far, 1e-9, u32::MAX),
        Err(KinError::TooManyParts { .. })
    ));
    let beyond = Joints(vec![0.0, 0.0, 0.0, (crate::MAX_TURNS + 1.0) * 2.0 * m::PI]);
    assert!(matches!(
        split_count(&chain, &from, &beyond, 0.01, u32::MAX),
        Err(KinError::AngleTooLarge { .. })
    ));
    // Far from the axis: a count, then the cap; beyond f64's range: an error.
    let huge = Joints(vec![0.0, 0.0, 1e150, 1.0]);
    assert!(matches!(
        split_count(&chain, &from, &huge, 0.01, u32::MAX),
        Err(KinError::TooManyParts { .. })
    ));
    let overflow = Joints(vec![0.0, f64::MAX, f64::MAX, 1.0]);
    assert_eq!(
        split_count(&chain, &from, &overflow, 0.01, u32::MAX),
        Err(KinError::NonFinite)
    );
    assert_eq!(
        split_count(
            &chain,
            &from,
            &Joints(vec![0.0, f64::NAN, 0.0, 1.0]),
            0.01,
            9
        ),
        Err(KinError::NonFinite)
    );
    assert_eq!(
        deviation_bound(&chain, &from, &Joints(vec![0.0; 3])),
        Err(KinError::WrongJointCount {
            expected: 4,
            got: 3
        })
    );
}

/// Rotary motion on a chain whose rotary motion is not solved is `NeedsRotaryMotion`; with the
/// rotaries still, the move is straight.
#[test]
fn other_chains_turn_no_joint() {
    let mut j = xyz();
    j.push(rotary(
        "A",
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Range::Continuous,
    ));
    j.push(rotary(
        "C",
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::ZERO,
        Range::Continuous,
    ));
    let trunnion = Chain::new(j, &["A", "C"], &["X", "Y", "Z"]).unwrap();
    let from = Joints(vec![0.0; 5]);
    let turned = Joints(vec![0.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        deviation_bound(&trunnion, &from, &turned),
        Err(KinError::NeedsRotaryMotion)
    );
    let moved = Joints(vec![1.0, 2.0, 3.0, 0.0, 0.0]);
    assert_eq!(deviation_bound(&trunnion, &from, &moved).unwrap(), 0.0);
    let mut j = xyz();
    j.push(rotary(
        "B",
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::ZERO,
        Range::Continuous,
    ));
    let head = Chain::new(j, &[], &["X", "Y", "Z", "B"]).unwrap();
    assert_eq!(
        split_count(
            &head,
            &Joints(vec![0.0; 4]),
            &Joints(vec![0.0, 0.0, 0.0, 1.0]),
            0.01,
            9
        ),
        Err(KinError::NeedsRotaryMotion)
    );
}

#[test]
fn joint_rates_of_a_move() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    let from = Joints(vec![0.0, 10.0, 20.0, deg(-30.0)]);
    let to = Joints(vec![-6.0, 10.0, 23.0, deg(60.0)]);
    let rates = joint_rates(&chain, &from, &to, 0.5).unwrap();
    let want = [12.0, 0.0, 6.0, 180.0];
    for (r, w) in rates.iter().zip(want) {
        assert!((r - w).abs() < 1e-9, "{rates:?}");
    }
    // A tip feed f along a path of length L takes L / f minutes.
    let (f, l) = (600.0, 30.0);
    let rates = joint_rates(&chain, &from, &to, l / f).unwrap();
    assert!((rates[3] - 90.0 * f / l).abs() < 1e-9);
    // A (index 3) at 1800 deg/min against 7200; X at 120 mm/min against 5000.
    let (i, ratio) = rate_ratio(&chain, &rates).unwrap().unwrap();
    assert_eq!(i, 3);
    assert!((ratio - 0.25).abs() < 1e-12);
    for minutes in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            joint_rates(&chain, &from, &to, minutes),
            Err(KinError::BadParameter {
                name: "minutes",
                ..
            })
        ));
    }
    assert!(matches!(
        joint_rates(&chain, &from, &to, f64::MIN_POSITIVE),
        Err(KinError::NonFinite)
    ));
    assert!(matches!(
        rate_ratio(&chain, &[1.0, 1.0, -1.0, 1.0]),
        Err(KinError::BadParameter { name: "rate", .. })
    ));
    assert!(matches!(
        rate_ratio(&chain, &[1.0]),
        Err(KinError::WrongJointCount { .. })
    ));
    // A max_feed of 0, or one so small that the ratio overflows, is an error, never a ratio
    // that scales a feed to 0.
    for max_feed in [0.0, 1e-320] {
        let mut j = xyz();
        j[0].max_feed = max_feed;
        let bad = Chain::new(j, &[], &["X", "Y", "Z"]).unwrap();
        assert!(matches!(
            rate_ratio(&bad, &[1.0, 1.0, 1.0]),
            Err(KinError::BadChain(_))
        ));
    }
}

/// Wrapped angles in (−π, π] along a path winding several turns either way, unwrapped one after
/// the other without hints, keep the turn count (steps under a half turn); with a hint at every
/// point, each takes its hint whatever the previous angle.
#[test]
fn unwrapping_over_many_turns() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 10.0, -5.0));
    let wrap = |a: f64| m::atan2(m::sin(a), m::cos(a));
    for (step, steps) in [
        (deg(37.0), 60),
        (deg(-41.0), 55),
        (deg(179.0), 12),
        (deg(-150.0), 15),
    ] {
        let mut prev = Joints(vec![0.0; 4]);
        for k in 1..=steps {
            let want = step * f64::from(k);
            let next = Joints(vec![f64::from(k), 0.0, 1.0, wrap(want)]);
            let got = unwrap(&chain, &prev, &next, &[]).unwrap();
            assert!(
                (got.0[3] - want).abs() < 1e-9,
                "step {k}: {} vs {want}",
                got.0[3]
            );
            // With the hint, from a previous angle turns away.
            let far = Joints(vec![0.0, 0.0, 0.0, -want]);
            let hinted = unwrap(&chain, &far, &next, &[(3, want)]).unwrap();
            assert!((hinted.0[3] - want).abs() < 1e-9);
            prev = got;
        }
        // Each path ends more than five turns from zero.
        assert!(prev.0[3].abs() > 5.0 * 2.0 * m::PI);
    }
}

/// `ik` with a hint several turns out returns that turn, and the pose round-trips; a hint that
/// is not a turn of the solution is `BadHint`.
#[test]
fn ik_follows_hints_over_many_turns() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 10.0, -5.0));
    let zero = Joints(vec![0.0; 4]);
    for turns in -7..=7 {
        let a = deg(25.0) + f64::from(turns) * 2.0 * m::PI;
        let want = Joints(vec![3.0, -2.0, 12.0, a]);
        let pose = fk(&chain, &want).unwrap();
        let got = ik(&chain, pose, &zero, &[(3, a)]).unwrap();
        assert!((got.0[3] - a).abs() < 1e-9);
        let back = fk(&chain, &got).unwrap();
        assert!((back.p - pose.p).length() < 1e-9);
        assert!(matches!(
            ik(&chain, pose, &zero, &[(3, a + 0.5)]),
            Err(KinError::BadHint { .. })
        ));
    }
}

// Poses whose tool axis misses the joint's axis (architecture §12.1, "Policies"): the tool axis
// passes the joint's axis at the distance `d`, which the linear joint across both carries (Y
// for A about X), and leans by `β` from the radial line through the tip, `d = ρ·sin β`.

/// The joints of the pose at `x` whose tool axis passes the joint's axis of
/// `one_rotary(X, pivot)` at `d` with the tip `h` along it from the foot of that distance:
/// machine Y is `pivot.y + d`, machine Z `pivot.z + h`.
fn beside(pivot: Vec3, x: f64, d: f64, h: f64, a: f64) -> Joints {
    Joints(vec![x, pivot.y + d, pivot.z + h, a])
}

/// The distance between the tool's line (the tip `p` along `u`) and the joint's axis (through
/// `c` along `d`), for `u` across `d`.
fn line_to_axis(p: Vec3, u: Vec3, c: Vec3, d: Vec3) -> f64 {
    let n = u.cross(d);
    ((p - c).dot(n) / n.length()).abs()
}

/// A pose beside the axis round-trips through `ik`: its tool axis passes the joint's axis at
/// `|d|`, its tip lies `ρ = √(d² + h²)` from it and leans by `asin(|d|/ρ)`, at offsets from a
/// hair to past the tip's height (a lean past 45°) and on both sides of the axis.
#[test]
fn poses_beside_the_axis_round_trip_through_ik() {
    for pivot in [Vec3::ZERO, Vec3::new(0.0, 10.0, -5.0)] {
        let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), pivot);
        let axis = Vec3::new(1.0, 0.0, 0.0);
        for d in [-15.0, -2.5, 1e-3, 0.5, 9.0] {
            for h in [0.6, 4.0, 30.0] {
                for a in [-200.0, -30.0, 0.0, 75.0, 1000.0] {
                    let q = beside(pivot, 7.0, d, h, deg(a));
                    let pose = fk(&chain, &q).unwrap();
                    let u = pose.axis.get();
                    assert!(u.dot(axis).abs() < 1e-12);
                    let at = line_to_axis(pose.p, u, pivot, axis);
                    assert!((at - f64::abs(d)).abs() < 1e-9, "{at} vs {d}");
                    let rho = (pose.p - pivot - axis * (pose.p - pivot).dot(axis)).length();
                    assert!((rho - (d * d + h * h).sqrt()).abs() < 1e-9);
                    let radial = (pose.p - pivot - axis * (pose.p - pivot).dot(axis)) * (1.0 / rho);
                    let lean = m::acos(radial.dot(u).clamp(-1.0, 1.0));
                    assert!((m::sin(lean) * rho - f64::abs(d)).abs() < 1e-9);
                    // Back through ik, with the angle as a hint and from a neighbour without.
                    let back = ik(&chain, pose, &Joints(vec![0.0; 4]), &[(3, deg(a))]).unwrap();
                    for (x, y) in back.0.iter().zip(&q.0) {
                        assert!((x - y).abs() < 1e-9, "{back:?} vs {q:?}");
                    }
                    let near = Joints(vec![0.0, 0.0, 0.0, deg(a) + 0.3]);
                    let free = ik(&chain, pose, &near, &[]).unwrap();
                    assert!((free.0[3] - deg(a)).abs() < 1e-9 && (free.0[1] - q.0[1]).abs() < 1e-9);
                }
            }
        }
    }
}

/// The deviation bound beside the axis, against densely sampled paths: ρ is the tip's own
/// distance from the joint's axis, never the offset or the height.
///
/// * `offset` at one height: a helix (Y and Z still), `|Δx⊥| = 0`, so the bound is the turn's
///   alone at ρ, and the path leaves its chord by the sagitta `ρ·(1 − cos(Δa/2))`;
/// * `lean`: the lean kept while ρ changes, Y and Z in proportion;
/// * a lean that changes along the move, and random moves whose offset exceeds the tip's height
///   (the tip within `2·|d|` of the axis, which the strategies refuse and `kin` does not judge).
#[test]
fn the_bound_holds_beside_the_axis() {
    let pivot = Vec3::new(0.0, 10.0, -5.0);
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), pivot);
    // Offset helices.
    for (d, h) in [(6.0, 8.0), (-9.0, 4.0), (0.5, 0.6), (20.0, 1.0)] {
        for turn in [1.0, 30.0, 90.0] {
            let from = beside(pivot, 0.0, d, h, deg(10.0));
            let to = beside(pivot, 12.0, d, h, deg(10.0 + turn));
            let mv = rotary_move(&chain, &from, &to).unwrap().unwrap();
            let rho = (d * d + h * h).sqrt();
            assert!((mv.radius - rho).abs() < 1e-12, "{} vs {rho}", mv.radius);
            assert_eq!(mv.cross_travel, 0.0);
            let sampled = sampled_deviation(&chain, &from, &to);
            let sagitta = rho * (1.0 - m::cos(deg(turn) / 2.0));
            assert!(sampled <= mv.deviation_bound() * (1.0 + 1e-9) + 1e-12);
            assert!(
                (sampled - sagitta).abs() <= 1e-9 * rho,
                "{sampled} vs {sagitta}"
            );
            assert!(sagitta / mv.deviation_bound() >= 0.94);
        }
    }
    // A kept lean: the tip from 12 to 20 mm at 25°, and from 3 to 40 mm at -60°.
    for (lean, r0, r1, turn) in [(25.0, 12.0, 20.0, 40.0), (-60.0, 3.0, 40.0, 120.0)] {
        let (s, c) = m::sin_cos_deg(lean);
        let from = beside(pivot, 0.0, r0 * s, r0 * c, deg(-20.0));
        let to = beside(pivot, 5.0, r1 * s, r1 * c, deg(-20.0 + turn));
        let mv = rotary_move(&chain, &from, &to).unwrap().unwrap();
        assert!((mv.radius - r1).abs() < 1e-9);
        assert!((mv.cross_travel - (r1 - r0)).abs() < 1e-9);
        let sampled = sampled_deviation(&chain, &from, &to);
        assert!(sampled <= mv.deviation_bound() * (1.0 + 1e-9), "{sampled}");
    }
    // Leans that change along the move, the tip near the axis: random offsets up to three
    // times the height.
    let mut rng = Rng(0x0FF_A715_5EED);
    let mut ratios = Vec::new();
    for _ in 0..200 {
        let h0 = rng.range(0.2, 15.0);
        let h1 = rng.range(0.2, 15.0);
        let from = beside(
            pivot,
            rng.range(-20.0, 20.0),
            rng.range(-3.0, 3.0) * h0,
            h0,
            rng.range(-7.0, 7.0),
        );
        let mut to = beside(
            pivot,
            from.0[0] + rng.range(-5.0, 5.0),
            rng.range(-3.0, 3.0) * h1,
            h1,
            0.0,
        );
        to.0[3] = from.0[3] + rng.range(-m::PI, m::PI);
        let bound = deviation_bound(&chain, &from, &to).unwrap();
        let sampled = sampled_deviation(&chain, &from, &to);
        assert!(
            sampled <= bound * (1.0 + 1e-9) + 1e-12,
            "sampled {sampled} above the bound {bound} for {from:?} -> {to:?}"
        );
        ratios.push(sampled / bound);
    }
    let typical = median(ratios);
    eprintln!("beside the axis: sampled / bound, median {typical:.3}");
    assert!(typical > 0.25, "median ratio {typical}");
}

/// Joint rates beside the axis against the IR's path sampled densely through `ik`.
///
/// An `offset` pass at one height is joint-linear: sampled at even steps of its tip path, the
/// joints move at the same rates at every step, those `joint_rates` gives the whole move for
/// `L / f` minutes with `L` the helix's length at the tip's ρ; Y and Z stand.
///
/// A lean changed along a straight tip path is not joint-linear: the sampled rates of Y and Z
/// pass the whole move's average, which is why the post holds each written part to the
/// joints' limits (`post::inverse`, M7.11) and not only the move.
#[test]
fn joint_rates_beside_the_axis_against_densely_sampled_paths() {
    let chain = one_rotary(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
    let f = 600.0;
    let (d, h, turn, dx): (f64, f64, f64, f64) = (7.0, 5.0, deg(80.0), 15.0);
    let rho = (d * d + h * h).sqrt();
    let from = beside(Vec3::ZERO, 0.0, d, h, 0.0);
    let to = beside(Vec3::ZERO, dx, d, h, turn);
    let length = ((rho * turn) * (rho * turn) + dx * dx).sqrt();
    let whole = joint_rates(&chain, &from, &to, length / f).unwrap();
    assert_eq!((whole[1], whole[2]), (0.0, 0.0));
    let n = 2000;
    let (p0, p1) = (fk(&chain, &from).unwrap(), fk(&chain, &to).unwrap());
    let helix = |s: f64| {
        // The IR's helix: the start pose turned about the joint's axis by -a(s), moved along it.
        let r = pathcraft_geom::Iso3::rotation_about(UnitVec3::X, Vec3::ZERO, -turn * s);
        pathcraft_geom::Pose::new(
            r.point(p0.p) + Vec3::new(dx * s, 0.0, 0.0),
            UnitVec3::new(r.vector(p0.axis.get())).unwrap(),
        )
    };
    assert!((helix(1.0).p - p1.p).length() < 1e-9);
    let step = length / f64::from(n) / f;
    let mut q = from.clone();
    for k in 1..=n {
        let s = f64::from(k) / f64::from(n);
        let next = ik(&chain, helix(s), &q, &[]).unwrap();
        let rates = joint_rates(&chain, &q, &next, step).unwrap();
        for (r, w) in rates.iter().zip(&whole) {
            assert!(
                (r - w).abs() <= 1e-6 * w.max(1.0),
                "step {k}: {rates:?} vs {whole:?}"
            );
        }
        q = next;
    }
    // A lean from -30° to +30° at ρ 15 with the tip on a straight 10 mm line and A turning 40°.
    let (s0, c0) = m::sin_cos_deg(-30.0);
    let a = beside(Vec3::ZERO, 0.0, 15.0 * s0, 15.0 * c0, 0.0);
    let pa = fk(&chain, &a).unwrap();
    let pb_axis = fk(&chain, &Joints(vec![0.0, 0.0, 0.0, deg(40.0)]))
        .unwrap()
        .axis;
    // The far tip 10 mm along X from the near one; its lean follows from A's angle.
    let pb = pathcraft_geom::Pose::new(pa.p + Vec3::new(10.0, 0.0, 0.0), pb_axis);
    let b = ik(&chain, pb, &a, &[(3, deg(40.0))]).unwrap();
    let length = 10.0;
    let average = joint_rates(&chain, &a, &b, length / f).unwrap();
    let (u0, u1) = (pa.axis.get(), pb.axis.get());
    let w = m::acos(u0.dot(u1));
    let mut q = a.clone();
    let mut fastest = [0.0f64; 4];
    for k in 1..=n {
        let s = f64::from(k) / f64::from(n);
        let u = (u0 * m::sin((1.0 - s) * w) + u1 * m::sin(s * w)) * (1.0 / m::sin(w));
        let pose = pathcraft_geom::Pose::new(pa.p + (pb.p - pa.p) * s, UnitVec3::new(u).unwrap());
        let next = ik(&chain, pose, &q, &[]).unwrap();
        let rates = joint_rates(&chain, &q, &next, length / f64::from(n) / f).unwrap();
        for (slot, r) in fastest.iter_mut().zip(rates) {
            *slot = slot.max(r);
        }
        q = next;
    }
    assert!((q.0[3] - b.0[3]).abs() < 1e-9);
    // A turns evenly along the great circle of its axis; the tip's line makes Y and Z uneven.
    assert!(
        (fastest[3] - average[3]).abs() <= 1e-6 * average[3],
        "{fastest:?} vs {average:?}"
    );
    assert!(
        fastest[1] > 1.2 * average[1] || fastest[2] > 1.2 * average[2],
        "{fastest:?} vs {average:?}"
    );
    eprintln!("a lean changed along a line: sampled peak {fastest:?}, average {average:?}");
}
