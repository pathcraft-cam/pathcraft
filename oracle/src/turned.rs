//! The exact checks at any fixed tool axis by a change of frame (M6.8; docs/oracle.md §2 step
//! 3b): the part and the workpiece-frame fixtures turned so that the tool axis `u` becomes +Z,
//! where the exact part check ([`crate::exact`]) is proven, and the move turned with them.
//!
//! A rotation is rigid, so a depth or a distance in the turned frame is the same in the
//! workpiece frame, and a point found there is turned back. Indexed work has few distinct tool
//! axes, so the turned solids are kept per axis, at most [`CACHE`] of them (the oldest goes).
//!
//! Source: Rodrigues' rotation formula, K. M. Lynch and F. C. Park, "Modern Robotics" (2017),
//! §3.2.3.3, with the sine and cosine of the angle taken from the cross and dot products of the
//! two unit vectors (no transcendental call).

use crate::exact::ExactPart;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;

/// Most turned frames kept at once.
pub(crate) const CACHE: usize = 8;

/// A rotation, as the rows of its matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turn {
    rows: [Vec3; 3],
}

impl Turn {
    /// The rotation taking the unit vector `u` to +Z about the axis `u × Z` (a half turn about
    /// X when `u` is −Z).
    pub fn to_z(u: Vec3) -> Turn {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let k = u.cross(z);
        let s = k.length();
        let c = u.dot(z);
        if s <= 1e-300 {
            let rows = if c > 0.0 {
                [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), z]
            } else {
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, -1.0, 0.0),
                    Vec3::new(0.0, 0.0, -1.0),
                ]
            };
            return Turn { rows };
        }
        let n = k * (1.0 / s);
        // R = I + s·K + (1 − c)·K², K the cross-product matrix of n.
        let kk = |i: usize, j: usize| -> f64 {
            let (x, y, w) = (n.x, n.y, n.z);
            let km = [[0.0, -w, y], [w, 0.0, -x], [-y, x, 0.0]];
            let k2 = |a: usize, b: usize| -> f64 {
                (0..3)
                    .map(|m| {
                        km.get(a).and_then(|r| r.get(m)).copied().unwrap_or(0.0)
                            * km.get(m).and_then(|r| r.get(b)).copied().unwrap_or(0.0)
                    })
                    .sum()
            };
            let id = if i == j { 1.0 } else { 0.0 };
            id + s * km.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0.0) + (1.0 - c) * k2(i, j)
        };
        let row = |i: usize| Vec3::new(kk(i, 0), kk(i, 1), kk(i, 2));
        Turn {
            rows: [row(0), row(1), row(2)],
        }
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        Vec3::new(
            self.rows[0].dot(v),
            self.rows[1].dot(v),
            self.rows[2].dot(v),
        )
    }

    /// The inverse rotation (the transpose).
    pub fn back(&self, v: Vec3) -> Vec3 {
        let [a, b, c] = self.rows;
        a * v.x + b * v.y + c * v.z
    }

    fn mesh(&self, m: &Mesh) -> Option<Mesh> {
        let v: Vec<Vec3> = m.vertices().iter().map(|&p| self.apply(p)).collect();
        Mesh::new(v, m.triangles().to_vec()).ok()
    }
}

/// A closed box mesh with outward triangles.
pub(crate) fn box_mesh(min: Vec3, max: Vec3) -> Option<Mesh> {
    let c = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let verts: Vec<Vec3> = (0..8).map(c).collect();
    let tris = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    Mesh::new(verts, tris).ok()
}

/// The part and the workpiece-frame fixtures in the frame where one tool axis is +Z.
#[derive(Debug, Clone)]
pub(crate) struct Turned {
    pub axis: UnitVec3,
    pub turn: Turn,
    pub part: Option<ExactPart>,
    /// `(fixture index, solid)` per workpiece-frame fixture.
    pub fixtures: Vec<(usize, ExactPart)>,
}

/// The turned frames, by tool axis (its exact bits), newest last. The cache holds what every
/// frame is built from, the part (when closed) and the workpiece-frame boxes, so a frame is
/// found by its axis alone and none can lack what another holds.
#[derive(Debug, Clone)]
pub(crate) struct TurnedCache {
    part: Option<Mesh>,
    /// `(fixture index, min, max)` per workpiece-frame fixture.
    fixtures: Vec<(usize, Vec3, Vec3)>,
    items: Vec<Turned>,
}

impl TurnedCache {
    /// A cache for `part` (`None` when it is not closed: no exact check) and the boxes
    /// `fixtures`.
    pub fn new(part: Option<Mesh>, fixtures: Vec<(usize, Vec3, Vec3)>) -> Self {
        TurnedCache {
            part,
            fixtures,
            items: Vec::new(),
        }
    }

    /// The frame where `axis` is +Z, built on first use. `Err` names what could not be turned
    /// (a mesh the rotation makes invalid), never a frame without it: a frame's part is present
    /// exactly when the cache holds one, and it holds every fixture.
    pub fn get(&mut self, axis: UnitVec3) -> Result<&Turned, String> {
        if let Some(i) = self.items.iter().position(|t| t.axis == axis) {
            let t = self.items.remove(i);
            self.items.push(t);
        } else {
            let turn = Turn::to_z(axis.get());
            let solid = |m: &Mesh| turn.mesh(m).map(|tm| ExactPart::new(&tm));
            let part = match &self.part {
                Some(m) => Some(solid(m).ok_or_else(|| {
                    "the part cannot be turned to the tool axis for the exact check".to_owned()
                })?),
                None => None,
            };
            let mut fixtures = Vec::new();
            for &(i, lo, hi) in &self.fixtures {
                let s = box_mesh(lo, hi)
                    .as_ref()
                    .and_then(solid)
                    .ok_or_else(|| format!("fixture {i} cannot be turned to the tool axis"))?;
                fixtures.push((i, s));
            }
            if self.items.len() >= CACHE {
                self.items.remove(0);
            }
            self.items.push(Turned {
                axis,
                turn,
                part,
                fixtures,
            });
        }
        let t = self
            .items
            .last()
            .ok_or_else(|| "no turned frame (internal)".to_owned())?;
        debug_assert_eq!(t.part.is_some(), self.part.is_some());
        debug_assert_eq!(t.fixtures.len(), self.fixtures.len());
        Ok(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_takes_the_axis_to_z_and_back() {
        let r2 = std::f64::consts::FRAC_1_SQRT_2;
        for u in [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, r2, r2),
            Vec3::new(0.6, 0.0, 0.8),
        ] {
            let t = Turn::to_z(u);
            let z = t.apply(u);
            assert!((z - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-15, "{u}: {z}");
            let p = Vec3::new(3.0, -2.0, 7.5);
            assert!((t.back(t.apply(p)) - p).length() < 1e-13, "{u}");
            assert!((t.apply(p).length() - p.length()).abs() < 1e-13, "{u}");
        }
    }

    /// Every frame holds the part and every fixture whatever axis built it first: the frame
    /// cannot be found without them (a frame built for the fixtures alone once hid the part).
    #[test]
    fn every_frame_holds_the_part_and_the_fixtures() {
        let part = box_mesh(Vec3::new(0.0, -8.0, -8.0), Vec3::new(40.0, 8.0, 8.0));
        let boxes = vec![(
            0,
            Vec3::new(50.0, -12.0, -12.0),
            Vec3::new(53.0, 12.0, 12.0),
        )];
        let mut c = TurnedCache::new(part, boxes);
        let r2 = std::f64::consts::FRAC_1_SQRT_2;
        let axes = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, r2, r2),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        for u in axes {
            let u = UnitVec3::new(u).expect("a unit axis");
            let t = c.get(u).expect("a frame");
            assert!(t.part.is_some() && t.fixtures.len() == 1, "{u:?}");
        }
        let mut none = TurnedCache::new(None, Vec::new());
        let t = none.get(UnitVec3::Z).expect("a frame");
        assert!(t.part.is_none() && t.fixtures.is_empty());
    }
}
