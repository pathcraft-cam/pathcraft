//! The parts of a turning move against densely sampled paths: the path the controller follows
//! between the written values (each joint linear, through `kin::fk`) stays within
//! the dialect's `linearize_tol` of the IR's path, with the words exact and as rounded.

use super::*;
use crate::MoveCtx;
use crate::RotarySetup;
use crate::Writer;
use crate::dialects;
use crate::dialects::Dialect;
use crate::dialects::Units;
use pathcraft_geom::UnitVec3;
use pathcraft_ir::FeedClass;
use pathcraft_ir::MoveKind;
use pathcraft_job::Machine;
use pathcraft_job::WcsRegister;

const LINUXCNC: &str = include_str!("../../../../machines/generic-linuxcnc-400x300.json");

/// The library's LinuxCNC router with an A axis about -X (RS274's positive turn), on the WCS
/// origin (D63).
fn machine() -> Machine {
    let mut m = Machine::from_json(LINUXCNC).unwrap();
    m.axes.push(pathcraft_job::Axis::Rotary {
        name: "A".into(),
        dir: [-1.0, 0.0, 0.0],
        pivot: [0.0, 150.0, -60.0],
        range: pathcraft_job::RotaryRange::Continuous(pathcraft_job::Continuous::Continuous),
        max_feed: 3600.0,
        max_accel: 600.0,
        removable: false,
        body: None,
    });
    m.kinematics.part_side = vec!["A".into()];
    m
}

pub(crate) fn with_ctx<R>(d: &Dialect, f: impl FnOnce(&MoveCtx<'_>) -> R) -> R {
    let m = machine();
    let on_a = pathcraft_job::Workholding::Rotary {
        joint: "A".into(),
        pivot: None,
    };
    let origin = m.wcs_hint.get(&WcsRegister::G54).copied();
    let chain = m.setup_chain(&on_a, origin).unwrap();
    let (k, dec, feed_dec) = Writer::new(d).scale();
    let c = MoveCtx {
        d,
        m: &m,
        chain: &chain,
        ix: chain.index("X").unwrap(),
        iy: chain.index("Y").unwrap(),
        iz: chain.index("Z").unwrap(),
        k,
        dec,
        feed_dec,
        safe_z: 30.0,
        keep_down: false,
        rotary: Some(RotarySetup {
            index: chain.index("A").unwrap(),
            letter: 'A',
            notes: [String::new(), String::new()],
        }),
    };
    f(&c)
}

/// Joint values (X, Y, Z, A in degrees) in the chain's order.
pub(crate) fn q(c: &MoveCtx<'_>, x: f64, y: f64, z: f64, a: f64) -> Joints {
    let mut v = vec![0.0; c.chain.joints().len()];
    v[c.ix] = x;
    v[c.iy] = y;
    v[c.iz] = z;
    v[c.rotary.as_ref().unwrap().index] = a.to_radians();
    Joints(v)
}

fn feed_move(to: Pose, shape: Shape) -> Move {
    Move {
        kind: MoveKind::Feed {
            f: 600.0,
            class: FeedClass::Cut,
        },
        shape,
        to,
        hint: vec![],
    }
}

/// `q` with its values rounded to the words the dialect writes.
fn as_written(c: &MoveCtx<'_>, q: &Joints) -> Joints {
    let r = c.rotary.as_ref().unwrap().index;
    let mut v = q.0.clone();
    for (i, x) in v.iter_mut().enumerate() {
        *x = if i == r {
            crate::rounded(x.to_degrees(), c.d.decimals.deg)
                .unwrap()
                .to_radians()
        } else {
            crate::rounded(*x * c.k, c.dec).unwrap() / c.k
        };
    }
    Joints(v)
}

/// The largest distance of the controller's path through `written` (joints linear between
/// them, from `start`) from the IR's path `ir(s)`, s in 0..=1, sampled densely.
fn deviation(c: &MoveCtx<'_>, start: &Joints, written: &[Joints], ir: &dyn Fn(f64) -> Vec3) -> f64 {
    const IR_SAMPLES: usize = 20_000;
    const PER_PART: usize = 100;
    let path: Vec<Vec3> = (0..=IR_SAMPLES)
        .map(|i| ir(i as f64 / IR_SAMPLES as f64))
        .collect();
    let seg_dist = |p: Vec3, a: Vec3, b: Vec3| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.dot(ab).max(1e-300)).clamp(0.0, 1.0);
        (p - (a + ab * t)).length()
    };
    let n = written.len();
    let mut worst = 0.0_f64;
    let mut from = start.clone();
    for (k, to) in written.iter().enumerate() {
        for i in 0..=PER_PART {
            let t = i as f64 / PER_PART as f64;
            let v: Vec<f64> = from
                .0
                .iter()
                .zip(&to.0)
                .map(|(a, b)| a + (b - a) * t)
                .collect();
            let p = pathcraft_kin::fk(c.chain, &Joints(v)).unwrap().p;
            // Near its own share of the IR's path.
            let s = (k as f64 + t) / n as f64;
            let lo = ((s - 2.0 / n as f64).max(0.0) * IR_SAMPLES as f64) as usize;
            let hi = (((s + 2.0 / n as f64).min(1.0) * IR_SAMPLES as f64) as usize).max(lo + 1);
            let d = (lo..hi.min(IR_SAMPLES))
                .map(|j| seg_dist(p, path[j], path[j + 1]))
                .fold(f64::INFINITY, f64::min);
            worst = worst.max(d);
        }
        from = to.clone();
    }
    worst
}

/// Posts nothing: plans the move from `q0` to `to` and measures its written path.
fn check(c: &MoveCtx<'_>, q0: &Joints, mv: &Move, hint: Option<f64>) -> (usize, f64, f64) {
    let from = pathcraft_kin::fk(c.chain, q0).unwrap();
    let hints: Vec<(usize, f64)> = hint
        .map(|h| (c.rotary.as_ref().unwrap().index, h.to_radians()))
        .into_iter()
        .collect();
    let next = c.solve(mv.to, q0, &hints).unwrap();
    let parts = parts(c, q0, from, &next, mv).unwrap();
    let ir: Box<dyn Fn(f64) -> Vec3> = match mv.shape {
        Shape::Line => {
            let (a, b) = (from.p, mv.to.p);
            Box::new(move |s| a + (b - a) * s)
        }
        Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let arc = WpArc {
                from: from.p,
                to: mv.to.p,
                center,
                normal,
                ccw,
                turns,
            };
            Box::new(move |s| arc.point(s))
        }
    };
    let exact = deviation(c, q0, &parts, &*ir);
    let written: Vec<Joints> = parts.iter().map(|p| as_written(c, p)).collect();
    let rounded = deviation(c, &as_written(c, q0), &written, &*ir);
    (parts.len(), exact, rounded)
}

#[test]
fn a_turning_line_stays_within_the_tolerance_exact_and_as_written() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        for (q0, q1) in [
            (q(c, 0.0, 0.0, 20.0, 0.0), q(c, 30.0, 0.0, 20.0, 40.0)),
            (q(c, 10.0, -5.0, 25.0, 0.0), q(c, 10.0, 5.0, 15.0, -60.0)),
            // Past a whole turn: the words are the unwrapped angles.
            (q(c, -20.0, 3.0, 12.0, 350.0), q(c, 5.0, -2.0, 18.0, 380.0)),
        ] {
            let to = pathcraft_kin::fk(c.chain, &q1).unwrap();
            let mv = feed_move(to, Shape::Line);
            let a1 = q1.0[c.rotary.as_ref().unwrap().index].to_degrees();
            let (n, exact, rounded) = check(c, &q0, &mv, Some(a1));
            let rho = 30.0;
            assert!(n > 1, "{n}");
            assert!(
                exact <= c.d.linearize_tol - rounding(c, rho),
                "{exact} in {n} parts"
            );
            assert!(rounded <= c.d.linearize_tol, "{rounded} in {n} parts");
        }
    });
}

#[test]
fn an_arc_about_the_joints_axis_is_one_line() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        // From the top at x 10 to the front at x 20: a quarter turn about +X with the tip.
        let q0 = q(c, 10.0, 0.0, 25.0, 0.0);
        let to = Pose::new(Vec3::new(20.0, -25.0, 0.0), -UnitVec3::Y);
        let mv = feed_move(
            to,
            Shape::Arc {
                center: Vec3::new(10.0, 0.0, 0.0),
                normal: UnitVec3::X,
                ccw: true,
                turns: 0,
            },
        );
        let (n, exact, rounded) = check(c, &q0, &mv, None);
        assert_eq!(n, 1);
        assert!(exact <= 1e-9, "{exact}");
        assert!(rounded <= c.d.linearize_tol, "{rounded}");
        // Two whole turns and a quarter, by hint.
        let mv = feed_move(
            to,
            Shape::Arc {
                center: Vec3::new(10.0, 0.0, 0.0),
                normal: UnitVec3::X,
                ccw: true,
                turns: 2,
            },
        );
        let (n, exact, _) = check(c, &q0, &mv, Some(810.0));
        assert_eq!(n, 1);
        assert!(exact <= 1e-9, "{exact}");
    });
}

#[test]
fn an_arc_about_a_line_beside_the_axis_is_cut_into_parts() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        // The arc's line lies 2 mm from the joint's axis: one line would leave it by up to 4 mm.
        let q0 = q(c, 10.0, 2.0, 25.0, 0.0);
        let to = Pose::new(Vec3::new(20.0, 2.0 - 25.0, 0.0), -UnitVec3::Y);
        let mv = feed_move(
            to,
            Shape::Arc {
                center: Vec3::new(10.0, 2.0, 0.0),
                normal: UnitVec3::X,
                ccw: true,
                turns: 0,
            },
        );
        let (n, exact, rounded) = check(c, &q0, &mv, None);
        assert!(n > 1, "{n}");
        assert!(exact <= c.d.linearize_tol - rounding(c, 27.0), "{exact}");
        assert!(rounded <= c.d.linearize_tol, "{rounded}");
    });
}

#[test]
fn the_count_is_the_fewest_the_bound_allows() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        let q0 = q(c, 0.0, 0.0, 20.0, 0.0);
        let q1 = q(c, 30.0, 0.0, 20.0, 40.0);
        let from = pathcraft_kin::fk(c.chain, &q0).unwrap();
        let to = pathcraft_kin::fk(c.chain, &q1).unwrap();
        let mv = feed_move(to, Shape::Line);
        let next = c.solve(to, &q0, &[]).unwrap();
        let n = parts(c, &q0, from, &next, &mv).unwrap().len() as f64;
        // The module's bound with the line's values: n parts fit, n - 1 do not.
        let a = 40.0_f64.to_radians();
        let rho = 20.0;
        let cross = (to.p - from.p - Vec3::new(1.0, 0.0, 0.0) * (to.p - from.p).x).length();
        let bound = (a * a * rho + 2.0 * a * (cross + a * rho)) / 8.0;
        let left = c.d.linearize_tol - rounding(c, rho);
        assert!(bound / (n * n) <= left);
        assert!(bound / ((n - 1.0) * (n - 1.0)) > left, "{n}");
    });
}

#[test]
fn a_move_whose_rounding_leaves_no_budget_is_an_error() {
    // Far from the axis: the angle's half step moves the tip too far.
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        let q0 = q(c, 0.0, 0.0, 200.0, 0.0);
        let q1 = q(c, 0.0, 0.0, 200.0, 10.0);
        let from = pathcraft_kin::fk(c.chain, &q0).unwrap();
        let to = pathcraft_kin::fk(c.chain, &q1).unwrap();
        let e = parts(c, &q0, from, &q1, &feed_move(to, Shape::Line)).unwrap_err();
        assert_eq!(e.code, "unsupported");
        assert!(
            e.message.contains("200.000 mm from the rotary axis") && e.message.contains("129.9 mm"),
            "{e}"
        );
    });
    // Inch output: half the diagonal of a 0.0001 in grid is 0.0022 mm.
    let mut inch = dialects::linuxcnc();
    inch.units = Units::Inch;
    with_ctx(&inch, |c| {
        assert!(rounding(c, 0.0) > c.d.linearize_tol);
        let q0 = q(c, 0.0, 0.0, 20.0, 0.0);
        let q1 = q(c, 0.0, 0.0, 20.0, 10.0);
        let from = pathcraft_kin::fk(c.chain, &q0).unwrap();
        let to = pathcraft_kin::fk(c.chain, &q1).unwrap();
        let e = parts(c, &q0, from, &q1, &feed_move(to, Shape::Line)).unwrap_err();
        assert_eq!(e.code, "unsupported");
        assert!(e.message.contains("post this program in mm"), "{e}");
    });
}

#[test]
fn the_rounding_budget_at_three_places() {
    let d = dialects::linuxcnc();
    with_ctx(&d, |c| {
        // Half the diagonal of the 0.001 mm grid, and 0.0005° at 30 mm from the axis.
        let linear = 0.0005 * 3.0_f64.sqrt();
        let want = linear + (30.0 + linear) * 0.0005_f64.to_radians();
        assert!((rounding(c, 30.0) - want).abs() < 1e-15);
    });
}
