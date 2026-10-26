use crate::Vec3;

/// An axis-aligned bounding box, `min <= max` per component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb3 {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb3 {
    /// The box around `points`; `None` when there are none or one is not finite.
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next().filter(|p| p.is_finite())?;
        let mut b = Aabb3 {
            min: first,
            max: first,
        };
        for p in it {
            if !p.is_finite() {
                return None;
            }
            b.min = b.min.min(p);
            b.max = b.max.max(p);
        }
        Some(b)
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    pub fn contains(&self, p: Vec3) -> bool {
        (self.min.x..=self.max.x).contains(&p.x)
            && (self.min.y..=self.max.y).contains(&p.y)
            && (self.min.z..=self.max.z).contains(&p.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_around_points() {
        let b = Aabb3::from_points([
            Vec3::new(1.0, -2.0, 3.0),
            Vec3::new(-1.0, 5.0, 0.0),
            Vec3::new(0.0, 0.0, 7.0),
        ])
        .unwrap();
        assert_eq!(b.min, Vec3::new(-1.0, -2.0, 0.0));
        assert_eq!(b.max, Vec3::new(1.0, 5.0, 7.0));
        assert_eq!(b.size(), Vec3::new(2.0, 7.0, 7.0));
        assert!(b.contains(Vec3::new(0.0, 0.0, 0.0)));
        assert!(!b.contains(Vec3::new(0.0, 0.0, 7.5)));
    }

    #[test]
    fn empty_or_non_finite_input_has_no_box() {
        assert_eq!(Aabb3::from_points([]), None);
        assert_eq!(Aabb3::from_points([Vec3::new(f64::NAN, 0.0, 0.0)]), None);
        assert_eq!(
            Aabb3::from_points([Vec3::ZERO, Vec3::new(0.0, f64::INFINITY, 0.0)]),
            None
        );
    }
}
