use std::fmt;
use std::ops::Add;
use std::ops::Mul;
use std::ops::Neg;
use std::ops::Sub;

/// A point or vector in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    /// Euclidean length; `sqrt` is IEEE-exact, so this is deterministic (architecture §10).
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// The x and y components (the plane of 2D geometry).
    pub fn xy(self) -> crate::Vec2 {
        crate::Vec2::new(self.x, self.y)
    }

    pub fn min(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    pub fn max(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f64) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

impl fmt::Display for Vec3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

/// A vector of length 1 (within rounding); only constructible through a checked normalisation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitVec3(Vec3);

impl UnitVec3 {
    pub const X: UnitVec3 = UnitVec3(Vec3::new(1.0, 0.0, 0.0));
    pub const Y: UnitVec3 = UnitVec3(Vec3::new(0.0, 1.0, 0.0));
    pub const Z: UnitVec3 = UnitVec3(Vec3::new(0.0, 0.0, 1.0));

    /// Normalises `v`; `None` for zero, subnormal-length or non-finite vectors.
    pub fn new(v: Vec3) -> Option<Self> {
        let len = v.length();
        if !v.is_finite() || !len.is_normal() {
            return None;
        }
        let u = v * (1.0 / len);
        u.is_finite().then_some(UnitVec3(u))
    }

    pub fn get(self) -> Vec3 {
        self.0
    }

    /// True when the axes are equal within `tol` per component.
    pub fn approx_eq(self, o: UnitVec3, tol: f64) -> bool {
        let d = self.0 - o.0;
        d.x.abs() <= tol && d.y.abs() <= tol && d.z.abs() <= tol
    }
}

impl Neg for UnitVec3 {
    type Output = UnitVec3;
    fn neg(self) -> UnitVec3 {
        UnitVec3(-self.0)
    }
}

/// A tool position in the workpiece frame: the tip and the tool axis (tip towards spindle,
/// architecture §4). 3-axis work uses `axis == UnitVec3::Z`; nothing assumes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub p: Vec3,
    pub axis: UnitVec3,
}

impl Pose {
    pub fn new(p: Vec3, axis: UnitVec3) -> Self {
        Pose { p, axis }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(-4.0, 0.5, 2.0);
        assert_eq!(a + b, Vec3::new(-3.0, 2.5, 5.0));
        assert_eq!(a - b, Vec3::new(5.0, 1.5, 1.0));
        assert_eq!(a * 2.0, Vec3::new(2.0, 4.0, 6.0));
        assert_eq!(a.dot(b), -4.0 + 1.0 + 6.0);
        assert_eq!(
            Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0)),
            Vec3::new(0.0, 0.0, 1.0)
        );
        assert_eq!(Vec3::new(3.0, 4.0, 12.0).length(), 13.0);
        assert_eq!(a.min(b), Vec3::new(-4.0, 0.5, 2.0));
        assert_eq!(a.max(b), Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn unit_vectors_reject_bad_input() {
        assert_eq!(UnitVec3::new(Vec3::new(0.0, 0.0, 5.0)), Some(UnitVec3::Z));
        assert_eq!(UnitVec3::new(Vec3::ZERO), None);
        assert_eq!(UnitVec3::new(Vec3::new(f64::NAN, 0.0, 1.0)), None);
        assert_eq!(UnitVec3::new(Vec3::new(f64::INFINITY, 0.0, 1.0)), None);
        assert_eq!(UnitVec3::new(Vec3::new(1e-300, 0.0, 0.0)), None);
        // Huge but finite components overflow the squared length; still rejected, not NaN.
        assert_eq!(UnitVec3::new(Vec3::new(1e300, 1e300, 0.0)), None);
        let u = UnitVec3::new(Vec3::new(1.0, 1.0, 1.0)).unwrap();
        assert!((u.get().length() - 1.0).abs() < 1e-15);
        assert!((-u).approx_eq(UnitVec3::new(Vec3::new(-2.0, -2.0, -2.0)).unwrap(), 1e-15));
    }
}
