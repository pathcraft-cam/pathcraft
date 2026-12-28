//! The oracle's own forward kinematics (docs/oracle.md §2 step 1b, architecture §5.1). It uses
//! only `pathcraft-kin`'s data types, never its `fk`/`ik`, so an inverse-kinematics bug in a post
//! shows up as a pose mismatch instead of hiding itself.
//!
//! Source: the product of exponentials of serial chains, K. M. Lynch and F. C. Park, "Modern
//! Robotics" (2017), §4.1, with each joint's screw given in the zero configuration; rotations by
//! Rodrigues' formula (ibid. §3.2.3.3). Conventions of architecture §5.1: joint values are the
//! G-code values (linear mm in the WCS, rotary degrees), the tool tip is at the WCS origin with
//! axis +Z when every joint is 0, and only rotary joints sit on the part side.

use pathcraft_gcode::Joints as GJoints;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;

/// A rigid motion `x ↦ r·x + t` as rows of a rotation matrix plus a translation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rigid {
    r: [Vec3; 3],
    t: Vec3,
}

impl Rigid {
    const ID: Rigid = Rigid {
        r: [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ],
        t: Vec3::ZERO,
    };

    fn rot(&self, v: Vec3) -> Vec3 {
        Vec3::new(self.r[0].dot(v), self.r[1].dot(v), self.r[2].dot(v))
    }

    fn apply(&self, p: Vec3) -> Vec3 {
        self.rot(p) + self.t
    }

    /// `self ∘ o`: first `o`, then `self`.
    fn after(&self, o: &Rigid) -> Rigid {
        let col = |i: usize| match i {
            0 => Vec3::new(o.r[0].x, o.r[1].x, o.r[2].x),
            1 => Vec3::new(o.r[0].y, o.r[1].y, o.r[2].y),
            _ => Vec3::new(o.r[0].z, o.r[1].z, o.r[2].z),
        };
        let c = [self.rot(col(0)), self.rot(col(1)), self.rot(col(2))];
        Rigid {
            r: [
                Vec3::new(c[0].x, c[1].x, c[2].x),
                Vec3::new(c[0].y, c[1].y, c[2].y),
                Vec3::new(c[0].z, c[1].z, c[2].z),
            ],
            t: self.apply(o.t),
        }
    }

    fn translation(t: Vec3) -> Rigid {
        Rigid { r: Rigid::ID.r, t }
    }

    /// Rotation by `deg` about the line through `pivot` along `u` (Rodrigues).
    fn rotation(u: Vec3, pivot: Vec3, deg: f64) -> Rigid {
        let (s, c) = m::sin_cos_deg(deg);
        let k = 1.0 - c;
        let (x, y, z) = (u.x, u.y, u.z);
        let r = [
            Vec3::new(c + x * x * k, x * y * k - z * s, x * z * k + y * s),
            Vec3::new(y * x * k + z * s, c + y * y * k, y * z * k - x * s),
            Vec3::new(z * x * k - y * s, z * y * k + x * s, c + z * z * k),
        ];
        let rot = Rigid { r, t: Vec3::ZERO };
        // x ↦ R(x − p) + p.
        Rigid {
            r,
            t: pivot - rot.rot(pivot),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FkError {
    WrongValueCount {
        expected: usize,
        got: usize,
    },
    NonFinite,
    /// A chain joint whose name is not a G-code axis letter X, Y, Z, A, B or C.
    UnknownAxis(String),
    /// The chain names a rotary axis the program's joints do not carry.
    MissingAxis(char),
    /// Subdivision needed more than [`MAX_PIECES`] pieces.
    TooManyPieces,
}

impl std::fmt::Display for FkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FkError::WrongValueCount { expected, got } => {
                write!(f, "{got} joint values for a chain of {expected} joints")
            }
            FkError::NonFinite => write!(f, "a joint value or the resulting pose is not finite"),
            FkError::UnknownAxis(n) => write!(f, "chain joint {n} is not an axis letter"),
            FkError::MissingAxis(c) => write!(f, "the program position has no {c} value"),
            FkError::TooManyPieces => write!(f, "the move needs more than {MAX_PIECES} pieces"),
        }
    }
}

fn motion(j: &Joint, v: f64) -> Rigid {
    match j.kind {
        JointKind::Linear { .. } => Rigid::translation(j.dir.get() * v),
        JointKind::Rotary { pivot, .. } => Rigid::rotation(j.dir.get(), pivot, v),
    }
}

/// Product of exponentials of one side, base outwards: `M₁(v₁) ∘ M₂(v₂) ∘ …`.
fn side(chain: &Chain, idx: &[usize], v: &[f64]) -> Rigid {
    let mut acc = Rigid::ID;
    for &i in idx {
        if let (Some(j), Some(&x)) = (chain.joints().get(i), v.get(i)) {
            acc = acc.after(&motion(j, x));
        }
    }
    acc
}

/// Inverse of a rigid motion (the rotation part is orthonormal).
fn inverse(a: &Rigid) -> Rigid {
    let rt = [
        Vec3::new(a.r[0].x, a.r[1].x, a.r[2].x),
        Vec3::new(a.r[0].y, a.r[1].y, a.r[2].y),
        Vec3::new(a.r[0].z, a.r[1].z, a.r[2].z),
    ];
    let inv = Rigid {
        r: rt,
        t: Vec3::ZERO,
    };
    Rigid {
        r: rt,
        t: -inv.rot(a.t),
    }
}

/// The tool pose in the workpiece frame for joint values in `Chain::joints` order (linear mm,
/// rotary **degrees**, as G-code commands them).
pub fn pose(chain: &Chain, values: &[f64]) -> Result<Pose, FkError> {
    if values.len() != chain.joints().len() {
        return Err(FkError::WrongValueCount {
            expected: chain.joints().len(),
            got: values.len(),
        });
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err(FkError::NonFinite);
    }
    let tool = side(chain, chain.tool_side(), values);
    let part = inverse(&side(chain, chain.part_side(), values));
    let tip = part.apply(tool.apply(Vec3::ZERO));
    let axis =
        UnitVec3::new(part.rot(tool.rot(Vec3::new(0.0, 0.0, 1.0)))).ok_or(FkError::NonFinite)?;
    if !tip.is_finite() {
        return Err(FkError::NonFinite);
    }
    Ok(Pose::new(tip, axis))
}

/// The chain's joint values for a parser position, by axis letter.
pub fn values(chain: &Chain, j: &GJoints) -> Result<Vec<f64>, FkError> {
    chain
        .joints()
        .iter()
        .map(|joint| {
            let letter = joint.name.trim().to_ascii_uppercase();
            match letter.as_str() {
                "X" => Ok(j.xyz.x),
                "Y" => Ok(j.xyz.y),
                "Z" => Ok(j.xyz.z),
                "A" => j.a.ok_or(FkError::MissingAxis('A')),
                "B" => j.b.ok_or(FkError::MissingAxis('B')),
                "C" => j.c.ok_or(FkError::MissingAxis('C')),
                _ => Err(FkError::UnknownAxis(joint.name.clone())),
            }
        })
        .collect()
}

/// The pose of a parser position.
pub fn pose_of(chain: &Chain, j: &GJoints) -> Result<Pose, FkError> {
    pose(chain, &values(chain, j)?)
}

/// A straight piece of tool motion in the workpiece frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseSegment {
    pub from: Pose,
    pub to: Pose,
}

impl PoseSegment {
    /// The length of the move's part across the start's tool axis (mm): 0 for a move straight
    /// along it, about 1e-15 mm for one at an index angle that is no multiple of 90°.
    pub fn across_axis(&self) -> f64 {
        let u = self.from.axis.get();
        let d = self.to.p - self.from.p;
        (d - u * d.dot(u)).length()
    }
}

/// Most pieces one move may be split into by [`subdivide`].
pub const MAX_PIECES: usize = 1 << 16;

/// Splits a joint-space move into pose segments, interpolating joints linearly as the
/// controller does, until each piece turns every rotary joint by at most a quarter turn and its
/// midpoint deviates from its chord by less than `tol` (mm, tip position; the axis deviation,
/// in radians times 1 mm, counts the same). The quarter turn comes first: a piece of whole
/// turns has its midpoint pose at its ends, so the midpoint alone would pass it (M6.6). A move
/// whose rotary joints do not change is one segment.
pub fn subdivide(
    chain: &Chain,
    from: &[f64],
    to: &[f64],
    tol: f64,
) -> Result<Vec<PoseSegment>, FkError> {
    let rotary_moves = chain
        .joints()
        .iter()
        .enumerate()
        .any(|(i, j)| j.is_rotary() && from.get(i) != to.get(i));
    let at = |s: f64| -> Result<Pose, FkError> {
        let v: Vec<f64> = from.iter().zip(to).map(|(a, b)| a + (b - a) * s).collect();
        pose(chain, &v)
    };
    // The largest change of a rotary joint over the whole move (degrees).
    let turn = chain
        .joints()
        .iter()
        .enumerate()
        .filter(|(_, j)| j.is_rotary())
        .filter_map(|(i, _)| Some((to.get(i)? - from.get(i)?).abs()))
        .fold(0.0f64, f64::max);
    let p0 = pose(chain, from)?;
    let p1 = pose(chain, to)?;
    if !rotary_moves {
        return Ok(vec![PoseSegment { from: p0, to: p1 }]);
    }
    let tol = if tol.is_finite() && tol > 0.0 {
        tol
    } else {
        1e-6
    };
    // Explicit stack of (s0, s1, pose0, pose1); pieces come out in order.
    let mut out = Vec::new();
    let mut stack = vec![(0.0f64, 1.0f64, p0, p1)];
    while let Some((s0, s1, a, b)) = stack.pop() {
        let mid = at(0.5 * (s0 + s1))?;
        let chord = (a.p + b.p) * 0.5;
        let axis_mid = (a.axis.get() + b.axis.get()) * 0.5;
        let dev = (mid.p - chord)
            .length()
            .max((mid.axis.get() - axis_mid).length());
        let fine = dev < tol && (s1 - s0) * turn <= 90.0;
        if fine || out.len() + stack.len() >= MAX_PIECES {
            if !fine {
                return Err(FkError::TooManyPieces);
            }
            out.push(PoseSegment { from: a, to: b });
        } else {
            let sm = 0.5 * (s0 + s1);
            // Push the second half first so the first half is processed next.
            stack.push((sm, s1, mid, b));
            stack.push((s0, sm, a, mid));
        }
    }
    Ok(out)
}
