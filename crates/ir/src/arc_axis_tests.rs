//! D143: a Simultaneous arc's end axis is compared with the axis turned by the arc at the angle
//! `ARC_RADIUS_TOL / r`. Arcs whose ends are computed independently, at any radius the IR accepts
//! and coordinates up to about 1000 mm, pass; an axis just past the angle is still refused.

use super::*;

/// A deterministic xorshift64 stream of numbers in [−1, 1).
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    fn unit(&mut self) -> UnitVec3 {
        loop {
            let v = Vec3::new(self.next(), self.next(), self.next());
            if v.length() > 0.1 {
                return UnitVec3::new(v).unwrap();
            }
        }
    }
}

/// An arc about a random line (a centre up to 1000 mm from the origin, any direction) of radius
/// `r`, its tool axis tilted from the radial direction by a fixed angle, so the axis turns on a
/// cone; each end computed on its own from its angle and its height, as a strategy would.
struct Arc {
    from: Pose,
    to: Pose,
    center: Vec3,
    normal: UnitVec3,
}

fn random_arc(noise: &mut Noise, r: f64) -> Arc {
    let center = Vec3::new(noise.next(), noise.next(), noise.next()) * 1000.0;
    let normal = noise.unit();
    let n = normal.get();
    let u = UnitVec3::new(n.cross(noise.unit().get())).unwrap().get();
    let v = n.cross(u);
    let tilt = noise.next();
    let (ct, st) = (m::cos(tilt), m::sin(tilt));
    let pose = |angle: f64, height: f64| {
        let radial = u * m::cos(angle) + v * m::sin(angle);
        Pose::new(
            center + radial * r + n * height,
            UnitVec3::new(radial * ct + n * st).unwrap(),
        )
    };
    let a0 = noise.next() * m::PI;
    let sweep = noise.next() * m::PI;
    Arc {
        from: pose(a0, noise.next() * 10.0),
        to: pose(a0 + sweep, noise.next() * 10.0),
        center,
        normal,
    }
}

#[test]
fn independently_computed_arcs_pass_at_every_radius() {
    let mut noise = Noise(0x5eed_d143);
    for r in [0.01, 0.1, 1.0] {
        let mut refused = Vec::new();
        for _ in 0..20_000 {
            let a = random_arc(&mut noise, r);
            if let Some(p) = turning_arc_problem(a.from, a.to, a.center, a.normal) {
                refused.push(p);
            }
        }
        assert!(
            refused.is_empty(),
            "r = {r}: {} refused, first: {}",
            refused.len(),
            refused[0]
        );
    }
}

#[test]
fn an_arc_carried_into_another_frame_still_passes() {
    // `Program::moved` maps every number again, which rounds them anew.
    let mut noise = Noise(0x0dd_f00d);
    let by = Iso3::rotation_about(noise.unit(), Vec3::new(400.0, -700.0, 250.0), 2.1);
    for _ in 0..2_000 {
        let a = random_arc(&mut noise, 0.01);
        let turn = |v: UnitVec3| UnitVec3::new(by.vector(v.get())).unwrap();
        let from = Pose::new(by.point(a.from.p), turn(a.from.axis));
        let to = Pose::new(by.point(a.to.p), turn(a.to.axis));
        let p = turning_arc_problem(from, to, by.point(a.center), turn(a.normal));
        assert_eq!(p, None);
    }
}

/// `axis` turned by `angle` towards a direction across it.
fn tilted(axis: UnitVec3, angle: f64) -> UnitVec3 {
    let a = axis.get();
    let across = UnitVec3::new(a.cross(Vec3::new(0.3, -0.5, 0.8)))
        .unwrap()
        .get();
    UnitVec3::new(a * m::cos(angle) + across * m::sin(angle)).unwrap()
}

#[test]
fn an_axis_just_past_the_angle_is_refused() {
    let mut noise = Noise(0xbad_a215);
    for r in [1e-5, 0.01, 0.1, 1.0, 20.0, 500.0] {
        let tol = arc_axis_tol(r);
        for _ in 0..200 {
            let a = random_arc(&mut noise, r);
            let off = |k: f64| {
                let to = Pose::new(a.to.p, tilted(a.to.axis, k * tol));
                turning_arc_problem(a.from, to, a.center, a.normal)
            };
            assert_eq!(off(0.5), None, "r = {r}: half the angle passes");
            let past = off(1.01).unwrap_or_default();
            assert!(
                past.contains("does not turn with the arc"),
                "r = {r}: {past}"
            );
        }
    }
    // The angle is the IR's arc-radius tolerance at the arc's radius.
    assert_eq!(arc_axis_tol(0.5), ARC_RADIUS_TOL / 0.5);
}

#[test]
fn validate_refuses_the_defect_and_names_the_angle() {
    let a = random_arc(&mut Noise(0xfeed), 0.1);
    let program = |to: Pose| Program {
        setup: "s".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op".into(),
                region: None,
            },
            axis_mode: AxisMode::Simultaneous,
            items: vec![
                Item::ToolChange {
                    tool: "t".into(),
                    number: 1,
                },
                Item::Spindle {
                    rpm: 10_000.0,
                    dir: SpindleDir::Cw,
                },
                Item::Move(Move {
                    kind: MoveKind::Feed {
                        f: 300.0,
                        class: FeedClass::Cut,
                    },
                    shape: Shape::Arc {
                        center: a.center,
                        normal: a.normal,
                        ccw: true,
                        turns: 0,
                    },
                    to,
                    hint: vec![],
                }),
            ],
        }],
    };
    assert_eq!(validate(&program(a.to), a.from), Ok(()));
    let bad = Pose::new(a.to.p, tilted(a.to.axis, 2.0 * arc_axis_tol(0.1)));
    let e = validate(&program(bad), a.from).unwrap_err();
    assert_eq!(e.len(), 1);
    assert!(
        e[0].message.contains("rad on an arc of radius 0.1"),
        "{}",
        e[0].message
    );
}
