//! Ramp and helix entries: descending into material along the cut instead of plunging.
//!
//! Source: no published algorithm; elementary geometry. A ramp descends at a constant angle
//! along the chain's own path (back and forth when the path is shorter than the ramp), so it
//! stays where the chain is allowed to cut, then retraces at depth to the chain's start. A helix
//! descends on a circle through the start, tangent to the chain's first move, then runs one flat
//! circle at depth so the floor inside it is cut level; its turns are IR arcs, which the post
//! writes as G2/G3 (or as chords on the circle where a controller has no verified arcs).

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::Shape;

/// Points with the shape of the move that ends at each.
pub type Path = Vec<(Vec3, Shape)>;

/// Caps on input-sized work (AGENTS.md rule 3).
const MAX_POINTS: usize = 1_000_000;

fn xy(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.y)
}

/// The ramp from `pts[0]` at height `top` down to `pts[0].z`: the descending moves, ending on
/// the path, and the moves at depth back along the path to `pts[0]`.
pub fn ramp(pts: &[Vec3], top: f64, angle: f64) -> Result<(Vec<Vec3>, Vec<Vec3>), String> {
    let Some(&first) = pts.first() else {
        return Err("an empty chain".to_owned());
    };
    let depth = first.z;
    let (s, c) = m::sin_cos_deg(angle);
    // s and the heights are finite (angles come from validated jobs, heights from the chain).
    if s.is_nan() || s <= 0.0 || top <= depth {
        return Ok((vec![first], vec![]));
    }
    let need = (top - depth) * c / s; // horizontal length of the ramp
    let path: Vec<Vec2> = pts.iter().map(|p| xy(*p)).collect();
    let seg = |i: usize| -> f64 {
        match (path.get(i), path.get(i + 1)) {
            (Some(a), Some(b)) => (*b - *a).length(),
            _ => 0.0,
        }
    };
    let total: f64 = (0..path.len().saturating_sub(1)).map(seg).sum();
    if total <= 1e-9 {
        return Err("the chain has no length to ramp along".to_owned());
    }
    if need / total > MAX_POINTS as f64 {
        return Err(format!(
            "the ramp needs {need:.1} mm of travel along a chain {total:.3} mm long; use a steeper angle"
        ));
    }
    // Ping-pong along the path; `pos` is the path coordinate of the current point.
    let n = path.len();
    let mut down = Vec::new();
    let mut done = 0.0;
    let (mut i, mut forward, mut pos) = (0usize, true, 0.0);
    let z_at = |d: f64| top - (top - depth) * (d / need).min(1.0);
    loop {
        let (j, len) = if forward {
            if i + 1 >= n {
                forward = false;
                continue;
            }
            (i + 1, seg(i))
        } else {
            if i == 0 {
                forward = true;
                continue;
            }
            (i - 1, seg(i - 1))
        };
        let (Some(&a), Some(&b)) = (path.get(i), path.get(j)) else {
            break;
        };
        if done + len >= need {
            let t = if len > 0.0 { (need - done) / len } else { 0.0 };
            let q = a + (b - a) * t;
            down.push(Vec3::new(q.x, q.y, depth));
            pos = if forward {
                pos + (need - done)
            } else {
                pos - (need - done)
            };
            break;
        }
        done += len;
        down.push(Vec3::new(b.x, b.y, z_at(done)));
        pos = if forward { pos + len } else { pos - len };
        i = j;
        if down.len() > MAX_POINTS {
            return Err("the ramp has too many moves".to_owned());
        }
    }
    // Back to the start at depth, through the path vertices before `pos`.
    let mut back = Vec::new();
    let mut acc = 0.0;
    let mut before: Vec<Vec2> = vec![];
    for k in 0..n {
        if let Some(&p) = path.get(k)
            && acc < pos - 1e-12
        {
            before.push(p);
        }
        acc += seg(k);
    }
    for p in before.into_iter().rev() {
        back.push(Vec3::new(p.x, p.y, depth));
    }
    if back.last().map(|b| xy(*b)) != Some(xy(first)) && pos > 1e-12 {
        back.push(first);
    }
    Ok((down, back))
}

/// The helix of radius `r` from height `top` down to `pts[0]`, ending there tangent to the
/// chain's first move, and the flat circle at depth after it: one IR arc per full turn (start
/// and end coincide in the plane), counter-clockwise about +Z, each ending on the start point.
/// The post writes them as G2/G3 pieces (architecture §6).
pub fn helix(pts: &[Vec3], top: f64, r: f64, angle: f64) -> Result<(Path, Path), String> {
    let (Some(&first), Some(&second)) = (pts.first(), pts.get(1)) else {
        return Err("a helix needs a chain with a first move".to_owned());
    };
    let depth = first.z;
    let dir = xy(second) - xy(first);
    let len = dir.length();
    if len <= 1e-9 {
        return Err("the chain's first move has no length".to_owned());
    }
    // Counter-clockwise around a centre on the left of the first move: tangent to it at the end.
    let centre = xy(first) + dir.perp() * (r / len);
    let (s, c) = m::sin_cos_deg(angle);
    if s.is_nan() || s <= 0.0 {
        return Err("the helix angle must be above 0".to_owned());
    }
    let pitch = 2.0 * m::PI * r * s / c; // depth per turn
    let turns = ((top - depth) / pitch).ceil().max(1.0);
    if turns.is_nan() || turns > MAX_POINTS as f64 {
        return Err("the helix has too many turns".to_owned());
    }
    let turns = turns as usize;
    let turn = |z: f64| {
        (
            Vec3::new(first.x, first.y, z),
            Shape::Arc {
                center: Vec3::new(centre.x, centre.y, z),
                normal: UnitVec3::Z,
                ccw: true,
                turns: 0,
            },
        )
    };
    let down = (1..=turns)
        .map(|k| {
            if k == turns {
                turn(depth)
            } else {
                turn(top - (top - depth) * (k as f64 / turns as f64))
            }
        })
        .collect();
    Ok((down, vec![turn(depth)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_on_a_long_cut_goes_down_once_and_back() {
        let pts = [Vec3::new(0.0, 0.0, -3.0), Vec3::new(100.0, 0.0, -3.0)];
        // 4 mm down at 45°: 4 mm along, then back.
        let (down, back) = ramp(&pts, 1.0, 45.0).unwrap();
        assert_eq!(down.len(), 1);
        assert!((down[0] - Vec3::new(4.0, 0.0, -3.0)).length() < 1e-12);
        assert_eq!(back, [Vec3::new(0.0, 0.0, -3.0)]);
    }

    #[test]
    fn a_short_cut_is_ramped_back_and_forth_at_the_angle() {
        let pts = [
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(2.0, 0.0, -3.0),
            Vec3::new(2.0, 1.0, -3.0),
        ];
        let (down, back) = ramp(&pts, 1.0, 10.0).unwrap();
        // Every move descends at most at 10°.
        let mut at = Vec3::new(0.0, 0.0, 1.0);
        for q in &down {
            let run = Vec2::new(q.x - at.x, q.y - at.y).length();
            let drop = at.z - q.z;
            assert!(
                drop <= run * m::sin_cos_deg(10.0).0 / m::sin_cos_deg(10.0).1 + 1e-9,
                "{at} -> {q}"
            );
            at = *q;
        }
        assert_eq!(down.last().unwrap().z, -3.0);
        // Ends back at the start at depth, on the path.
        assert_eq!(
            *back.last().unwrap_or(down.last().unwrap()),
            Vec3::new(0.0, 0.0, -3.0)
        );
        assert!(back.iter().all(|q| q.z == -3.0));
        // No length at all is an error.
        assert!(ramp(&[pts[0], pts[0]], 1.0, 10.0).is_err());
    }

    #[test]
    fn a_helix_ends_tangent_at_the_start_and_stays_within_its_circle() {
        let pts = [Vec3::new(10.0, 0.0, -2.0), Vec3::new(20.0, 0.0, -2.0)];
        let (down, flat) = helix(&pts, 1.0, 1.5, 5.0).unwrap();
        assert_eq!(down.last().unwrap().0, pts[0]);
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].0, pts[0]);
        // Every move is a full counter-clockwise turn about the centre 1.5 mm left of the first
        // move, ending on the start point: tangent to the first move there.
        for (q, s) in down.iter().chain(&flat) {
            assert_eq!((q.x, q.y), (10.0, 0.0));
            assert_eq!(
                *s,
                Shape::Arc {
                    center: Vec3::new(10.0, 1.5, q.z),
                    normal: UnitVec3::Z,
                    ccw: true,
                    turns: 0
                }
            );
        }
        // Depth per turn at most 2π r tan 5°, evenly down to the depth.
        let pitch = 2.0 * m::PI * 1.5 * m::sin_cos_deg(5.0).0 / m::sin_cos_deg(5.0).1;
        let turns = (3.0 / pitch).ceil() as usize;
        assert_eq!(down.len(), turns);
        let mut z = 1.0;
        for (q, _) in &down {
            assert!(z - q.z <= pitch + 1e-12 && q.z < z);
            z = q.z;
        }
        assert_eq!(z, -2.0);
    }
}
