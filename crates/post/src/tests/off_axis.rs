//! Whole programs whose tool axis misses the rotary joint's axis (architecture §12.1, "Policies":
//! a tool axis that passes the joint's axis at the distance `d`, carried by machine Y for A
//! about X). Nothing here is new behaviour: the post's parts, inverse time, joint rates and
//! envelope as M7.10 and M7.11 wrote them, on the poses the `offset`, `lean` and `accessible`
//! policies give.

use super::*;

/// The pose at A = `deg` whose machine Y is `d` and machine Z is `h` (WCS), at `x`: the tool
/// axis passes the joint's axis at `d`, and the tip lies `√(d² + h²)` from it, leaning by
/// `atan(d / h)` from the radial line through it.
fn beside(x: f64, d: f64, h: f64, deg: f64) -> Pose {
    let a = axis_at(deg);
    let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
    // Machine +Y at A = `deg`, in the workpiece frame: across the joint and the tool axis.
    let across = Vec3::new(0.0, c, s);
    Pose::new(Vec3::new(x, 0.0, 0.0) + across * d + a.get() * h, a)
}

fn plunge(p: Pose) -> Item {
    mv(
        MoveKind::Feed {
            f: 300.0,
            class: FeedClass::Plunge,
        },
        p,
    )
}

/// The value of `letter`'s word on `line`, if it has one.
fn word(line: &str, letter: char) -> Option<f64> {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(letter))
        .and_then(|v| v.parse().ok())
}

/// An `offset` pass at one height is one exact helix about the joint's axis: one `G93` line
/// with X and A only (Y keeps the offset, Z the height), its F the IR feed over the tip's own
/// helix, `√((ρ·Δa)² + Δx²)` with ρ the tip's distance from the axis, neither `d` nor the
/// height. Also where the tip is nearer the axis than twice the offset (lean past 30°), which
/// the strategies refuse and the post does not judge.
#[test]
fn an_offset_pass_at_one_height_is_one_helix_in_inverse_time() {
    let m = rotary_machine(continuous());
    for (d, h) in [(6.0, 8.0), (-9.0, 4.0), (2.5, 20.0)] {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, SAFE_R),
            rapid(10.0, d, SAFE_R),
            plunge(beside(10.0, d, h, 0.0)),
            about_a(cut(500.0), beside(20.0, d, h, 90.0), 0, None),
        ]);
        let files = run_g93(items, &m).unwrap();
        let lines = after_wcs(&files[0].text);
        let turning = inverse_lines(&files[0].text);
        assert_eq!(turning.len(), 1, "{lines:?}");
        let (line, f) = turning[0];
        assert_eq!(word(line, 'X'), Some(20.0), "{line}");
        assert_eq!(word(line, 'A'), Some(90.0), "{line}");
        assert_eq!((word(line, 'Y'), word(line, 'Z')), (None, None), "{line}");
        let rho = (d * d + h * h).sqrt();
        let arc = rho * std::f64::consts::FRAC_PI_2;
        let helix = (arc * arc + 100.0).sqrt();
        assert_eq!(
            line,
            format!("G1 X20 A90 F{}", fmt_fixed(500.0 / helix, 3).unwrap()),
            "d {d}, h {h}"
        );
        assert!((f - 500.0 / helix).abs() <= 0.0005, "{f}");
        // The offset is on machine Y before the pass and stays there.
        let y = lines.iter().rev().find_map(|l| word(l, 'Y')).unwrap();
        assert_eq!(y, d, "{lines:?}");
    }
}

/// The deviation bound and the parts hold beside the axis: a `lean` move (the lean kept, the
/// tip's distance changing) and a move whose lean changes along it (as `accessible` makes
/// them) are written as several `G93` lines, each within the joints' rates, and the
/// controller's path through the written words, densely sampled, stays within
/// `linearize_tol` of the IR's straight tip path.
#[test]
fn turning_lines_beside_the_axis_are_cut_into_parts_within_the_tolerance() {
    let m = rotary_machine(continuous());
    let d = linuxcnc_g93();
    let (sl, cl) = pathcraft_geom::m::sin_cos_deg(25.0);
    for (from, to) in [
        // `lean`: 25° from radial, the tip from 12 to 20 mm from the axis while A turns 40°.
        (
            beside(10.0, 12.0 * sl, 12.0 * cl, 0.0),
            beside(18.0, 20.0 * sl, 20.0 * cl, 40.0),
        ),
        // `accessible`-like: the lean from -30° to +35° at about 15 mm while A turns 50°.
        (beside(10.0, -7.5, 13.0, 0.0), beside(14.0, 8.6, 12.3, 50.0)),
    ] {
        let mut items = head(1);
        items.extend([
            rapid(from.p.x, 0.0, SAFE_R),
            rapid(from.p.x, from.p.y, SAFE_R),
            plunge(from),
            mv(cut(150.0), to),
        ]);
        let files = run_blocks_on(vec![(AxisMode::Simultaneous, items)], &m, &d).unwrap();
        let text = &files[0].text;
        let turning = inverse_lines(text);
        assert!(turning.len() > 1, "{text}");
        // The written path, joint-linear between the words, against the IR's line.
        let mut at = [from.p.x, from.p.y, from.p.z, 0.0];
        let start = at;
        let chain = m
            .setup_chain(&on_a(), m.wcs_hint.get(&WcsRegister::G54).copied())
            .unwrap();
        let ia = chain.index("A").unwrap();
        let tip = |v: [f64; 4]| {
            let mut q = vec![0.0; chain.joints().len()];
            q[chain.index("X").unwrap()] = v[0];
            q[chain.index("Y").unwrap()] = v[1];
            q[chain.index("Z").unwrap()] = v[2];
            q[ia] = v[3].to_radians();
            pathcraft_kin::fk(&chain, &pathcraft_kin::Joints(q))
                .unwrap()
                .p
        };
        assert!((tip(start) - from.p).length() < 1e-9);
        let (a, b) = (from.p, to.p);
        let off_line = |p: Vec3| {
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
            (p - (a + ab * t)).length()
        };
        let mut worst = 0.0_f64;
        for (line, _) in &turning {
            let mut next = at;
            for (k, letter) in ['X', 'Y', 'Z', 'A'].into_iter().enumerate() {
                if let Some(v) = word(line, letter) {
                    next[k] = v;
                }
            }
            for i in 0..=200 {
                let t = f64::from(i) / 200.0;
                let v = [0, 1, 2, 3].map(|k| at[k] + (next[k] - at[k]) * t);
                worst = worst.max(off_line(tip(v)));
            }
            at = next;
        }
        assert!((tip(at) - b).length() < 2e-3, "ends at {} for {b}", tip(at));
        assert!(
            worst <= d.linearize_tol,
            "{worst} in {} lines",
            turning.len()
        );
        eprintln!(
            "beside the axis: {} lines, the written path within {worst:.6} mm of the IR's",
            turning.len()
        );
    }
}

/// Where the tip barely moves while the tool axis turns (a lean changed in place), the linear
/// axes and the joint travel far further than the tip: inverse time's F is the IR feed over the
/// tip's short path, so the joint's rate passes its `max_feed`, and the line is `feed_limit`,
/// never a lowered feed or an F the machine cannot follow. Linking lowers such a feed
/// (`feed_limited`); at the feed it gives, the line is written.
#[test]
fn a_lean_changed_in_place_runs_the_joints_past_the_tips_feed() {
    let m = rotary_machine(continuous());
    // The tip moves 0.5 mm along X while the lean goes from 0 to 20° at 20 mm.
    let from = beside(10.0, 0.0, 20.0, 0.0);
    let (sl, cl) = pathcraft_geom::m::sin_cos_deg(20.0);
    // At A = 20°, the tip 20 mm from the axis on the line through it at A = 0.
    let to = beside(10.5, 20.0 * sl, 20.0 * cl, 20.0);
    assert!((to.p - from.p - Vec3::new(0.5, 0.0, 0.0)).length() < 1e-9);
    let program = |f: f64| {
        let mut items = head(1);
        items.extend([rapid(10.0, 0.0, SAFE_R), plunge(from), mv(cut(f), to)]);
        items
    };
    let e = run_g93(program(500.0), &m).unwrap_err();
    assert_eq!(e.code, "feed_limit", "{e}");
    assert!(e.message.contains("joint A"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
    // 20° of A over about 0.5 mm of tip: A's 3600°/min allows about 90 mm/min of tip feed.
    let files = run_g93(program(60.0), &m).unwrap();
    let turning = inverse_lines(&files[0].text);
    assert!(!turning.is_empty());
    // Every line's joint travel per minute (1/F minutes) is within A's and the linear limits.
    let mut at = [10.0, 0.0, 20.0, 0.0];
    for (line, f) in &turning {
        let mut next = at;
        for (k, letter) in ['X', 'Y', 'Z', 'A'].into_iter().enumerate() {
            if let Some(v) = word(line, letter) {
                next[k] = v;
            }
        }
        let minutes = 1.0 / f;
        let linear = (0..3)
            .map(|k| (next[k] - at[k]) * (next[k] - at[k]))
            .sum::<f64>()
            .sqrt();
        assert!(
            (next[3] - at[3]).abs() / minutes <= 3600.0 * 1.000001,
            "{line}"
        );
        assert!(linear / minutes <= 5000.0 * 1.000001, "{line}");
        at = next;
    }
    // The linear axes travel further than the tip: Y and Z carry the lean.
    assert!((at[1] - 20.0 * sl).abs() < 1e-3 && (at[2] - 20.0 * cl).abs() < 1e-3);
}

/// The envelope across the joint: an offset is a travel of machine Y, checked at every written
/// point. Y's travel here ends 10 mm either side of the joint's axis: an offset of 12 mm is
/// `envelope` at the move that reaches it, and a move whose ends keep Y within 10 mm while its
/// middle needs more (the tool axis turning about a tip 10.5 mm from the axis, from A = 30° to
/// A = 150°, where Y = 10.5·sin A peaks at 10.5) is `envelope` at that move. With 11 mm of
/// travel both are written.
#[test]
fn the_envelope_across_the_joint_holds_along_a_move_beside_the_axis() {
    let narrow = |half: f64| {
        let mut m = rotary_machine(continuous());
        for axis in &mut m.axes {
            if let pathcraft_job::Axis::Linear { name, min, max, .. } = axis
                && name == "Y"
            {
                *min = 150.0 - half;
                *max = 150.0 + half;
            }
        }
        m
    };
    let offset = |d: f64| {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, SAFE_R),
            rapid(10.0, d, SAFE_R),
            plunge(beside(10.0, d, 8.0, 0.0)),
            about_a(cut(300.0), beside(20.0, d, 8.0, 60.0), 0, None),
        ]);
        items
    };
    let e = run_g93(offset(12.0), &narrow(10.0)).unwrap_err();
    assert_eq!(e.code, "envelope", "{e}");
    assert!(e.message.contains("joint Y"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(4)));
    assert!(run_g93(offset(9.5), &narrow(10.0)).is_ok());
    // The tip at (10, 0, 10.5) seen at A = 30°: Y = 10.5·sin 30° = 5.25, Z = 10.5·cos 30°.
    let r = 10.5;
    let tip_at = |x: f64, deg: f64| {
        let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
        beside(x, r * s, r * c, deg)
    };
    let swing = || {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, SAFE_R),
            about_a(MoveKind::Rapid, beside(10.0, 0.0, SAFE_R, 30.0), 0, None),
            rapid_to(beside(10.0, r * 0.5, SAFE_R, 30.0)),
            plunge(tip_at(10.0, 30.0)),
            mv(cut(20.0), tip_at(11.0, 150.0)),
        ]);
        items
    };
    assert!((tip_at(10.0, 30.0).p - Vec3::new(10.0, 0.0, r)).length() < 1e-9);
    assert!((tip_at(11.0, 150.0).p - Vec3::new(11.0, 0.0, r)).length() < 1e-9);
    let e = run_g93(swing(), &narrow(10.0)).unwrap_err();
    assert_eq!(e.code, "envelope", "{e}");
    assert!(e.message.contains("joint Y"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(7)));
    let files = run_g93(swing(), &narrow(11.0)).unwrap();
    // Every written Y within the travel, and the largest near the peak.
    let ys: Vec<f64> = files[0].text.lines().filter_map(|l| word(l, 'Y')).collect();
    let top = ys.iter().copied().fold(f64::MIN, f64::max);
    assert!(top <= 11.0 && top > 10.4, "{ys:?}");
}

fn rapid_to(p: Pose) -> Item {
    mv(MoveKind::Rapid, p)
}
