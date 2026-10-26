//! Rotations and rigid transforms.
//!
//! Source: Rodrigues' rotation formula, R = I + sin θ [k]ₓ + (1 − cos θ) [k]ₓ², as in K. M. Lynch
//! and F. C. Park, "Modern Robotics" (2017), §3.2.3.

use crate::UnitVec3;
use crate::Vec3;
use crate::m;

/// A 3×3 rotation matrix, row-major.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rot3(pub [[f64; 3]; 3]);

impl Rot3 {
    pub const IDENTITY: Rot3 = Rot3([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// Rotation by `angle` radians about `axis`, positive by the right-hand rule.
    pub fn about(axis: UnitVec3, angle: f64) -> Rot3 {
        let k = axis.get();
        let (s, c) = (m::sin(angle), m::cos(angle));
        let t = 1.0 - c;
        Rot3([
            [
                c + k.x * k.x * t,
                k.x * k.y * t - k.z * s,
                k.x * k.z * t + k.y * s,
            ],
            [
                k.y * k.x * t + k.z * s,
                c + k.y * k.y * t,
                k.y * k.z * t - k.x * s,
            ],
            [
                k.z * k.x * t - k.y * s,
                k.z * k.y * t + k.x * s,
                c + k.z * k.z * t,
            ],
        ])
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        let r = &self.0;
        Vec3::new(
            r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z,
            r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z,
            r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z,
        )
    }

    /// `self ∘ o`: apply `o` first.
    pub fn then_after(&self, o: &Rot3) -> Rot3 {
        let (a, b) = (&self.0, &o.0);
        let mut out = [[0.0; 3]; 3];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
            }
        }
        Rot3(out)
    }

    /// The inverse (the transpose, for a rotation).
    pub fn inverse(&self) -> Rot3 {
        let r = &self.0;
        Rot3([
            [r[0][0], r[1][0], r[2][0]],
            [r[0][1], r[1][1], r[2][1]],
            [r[0][2], r[1][2], r[2][2]],
        ])
    }
}

/// A rigid transform: `x ↦ rot · x + trans`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iso3 {
    pub rot: Rot3,
    pub trans: Vec3,
}

impl Iso3 {
    pub const IDENTITY: Iso3 = Iso3 {
        rot: Rot3::IDENTITY,
        trans: Vec3::ZERO,
    };

    pub fn translation(t: Vec3) -> Iso3 {
        Iso3 {
            rot: Rot3::IDENTITY,
            trans: t,
        }
    }

    /// Rotation by `angle` radians about the line through `pivot` along `axis`.
    pub fn rotation_about(axis: UnitVec3, pivot: Vec3, angle: f64) -> Iso3 {
        let rot = Rot3::about(axis, angle);
        Iso3 {
            rot,
            trans: pivot - rot.apply(pivot),
        }
    }

    pub fn point(&self, p: Vec3) -> Vec3 {
        self.rot.apply(p) + self.trans
    }

    pub fn vector(&self, v: Vec3) -> Vec3 {
        self.rot.apply(v)
    }

    /// `self ∘ o`: apply `o` first.
    pub fn then_after(&self, o: &Iso3) -> Iso3 {
        Iso3 {
            rot: self.rot.then_after(&o.rot),
            trans: self.rot.apply(o.trans) + self.trans,
        }
    }

    pub fn inverse(&self) -> Iso3 {
        let inv = self.rot.inverse();
        Iso3 {
            rot: inv,
            trans: -inv.apply(self.trans),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    #[test]
    fn quarter_turns() {
        let r = Rot3::about(UnitVec3::Z, m::PI / 2.0);
        assert!(close(
            r.apply(Vec3::new(1.0, 0.0, 0.0)),
            Vec3::new(0.0, 1.0, 0.0)
        ));
        let r = Rot3::about(UnitVec3::X, m::PI / 2.0);
        assert!(close(
            r.apply(Vec3::new(0.0, 1.0, 0.0)),
            Vec3::new(0.0, 0.0, 1.0)
        ));
        let r = Rot3::about(UnitVec3::Y, m::PI / 2.0);
        assert!(close(
            r.apply(Vec3::new(0.0, 0.0, 1.0)),
            Vec3::new(1.0, 0.0, 0.0)
        ));
    }

    #[test]
    fn rotation_about_a_pivot_and_inverse() {
        let t = Iso3::rotation_about(UnitVec3::Z, Vec3::new(1.0, 1.0, 0.0), m::PI);
        assert!(close(
            t.point(Vec3::new(2.0, 1.0, 5.0)),
            Vec3::new(0.0, 1.0, 5.0)
        ));
        assert!(close(
            t.point(Vec3::new(1.0, 1.0, 3.0)),
            Vec3::new(1.0, 1.0, 3.0)
        ));
        let a = Iso3::rotation_about(
            UnitVec3::new(Vec3::new(1.0, 2.0, 3.0)).unwrap(),
            Vec3::new(4.0, -1.0, 2.0),
            0.7,
        );
        let b = Iso3::translation(Vec3::new(1.0, 2.0, 3.0)).then_after(&a);
        let p = Vec3::new(-3.0, 5.0, 0.5);
        assert!(close(b.inverse().point(b.point(p)), p));
        assert!(close(b.point(p), a.point(p) + Vec3::new(1.0, 2.0, 3.0)));
    }
}
