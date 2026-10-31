//! Ramp and helix entries: descending into material along the cut instead of plunging.
//!
//! Source: no published algorithm; elementary geometry. A ramp descends at a constant angle
//! along the chain's own path (back and forth when the path is shorter than the ramp), so it
//! stays where the chain is allowed to cut, then retraces at depth to the chain's start. It
//! stays on or above the chain only where the chain is no higher than its start, so a chain
//! that rises within the ramp's reach (a 3D finishing pass) refuses a ramp. A helix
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

const TAU: f64 = 2.0 * m::PI;

fn xy(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.y)
}

/// An arc move's centre, direction (counter-clockwise about +Z) and sweep (rad, above 0).
type ArcOf = (Vec2, bool, f64);

/// The moves of a path: `pts[k]` is reached by a move of shape `shapes[k]` (`shapes[0]` is
/// not used), each straight or an arc about the tool axis +Z.
struct Moves<'a> {
    pts: &'a [Vec3],
    shapes: &'a [Shape],
}

impl Moves<'_> {
    fn count(&self) -> usize {
        self.pts.len().saturating_sub(1)
    }

    /// Move `i` (from `pts[i]` to `pts[i + 1]`): its ends in the plane and, for an arc, its
    /// centre, direction and sweep (rad, above 0).
    fn get(&self, i: usize) -> Option<(Vec2, Vec2, Option<ArcOf>)> {
        let (a, b) = (xy(*self.pts.get(i)?), xy(*self.pts.get(i + 1)?));
        match self.shapes.get(i + 1).copied().unwrap_or(Shape::Line) {
            Shape::Line => Some((a, b, None)),
            Shape::Arc {
                center, ccw, turns, ..
            } => {
                let c = xy(center);
                let (r0, r1) = (a - c, b - c);
                let a0 = m::atan2(r0.y, r0.x);
                let a1 = m::atan2(r1.y, r1.x);
                let full = (b - a).length() <= 1e-9;
                let turn = if full {
                    TAU
                } else {
                    let d = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(TAU);
                    if d <= 0.0 { TAU } else { d }
                };
                Some((a, b, Some((c, ccw, turn + TAU * turns as f64))))
            }
        }
    }

    /// The length of move `i` in the plane.
    fn len(&self, i: usize) -> f64 {
        match self.get(i) {
            Some((a, b, None)) => (b - a).length(),
            Some((a, _, Some((c, _, sweep)))) => (a - c).length() * sweep,
            None => 0.0,
        }
    }

    /// The point `d` along move `i` from its start (`forward`) or from its end, and the shape
    /// of the move there from that end.
    fn along(&self, i: usize, forward: bool, d: f64) -> Option<(Vec2, MoveShape)> {
        let (a, b, arc) = self.get(i)?;
        let (from, to) = if forward { (a, b) } else { (b, a) };
        match arc {
            None => {
                let len = (to - from).length();
                let t = if len > 0.0 { (d / len).min(1.0) } else { 0.0 };
                Some((from + (to - from) * t, MoveShape::Line))
            }
            Some((c, ccw, sweep)) => {
                let ccw = ccw == forward;
                let r = from - c;
                let radius = r.length();
                let turn = if radius > 0.0 {
                    (d / radius).min(sweep)
                } else {
                    0.0
                };
                let a0 = m::atan2(r.y, r.x);
                let a = a0 + if ccw { turn } else { -turn };
                let q = if turn >= sweep {
                    to
                } else {
                    c + Vec2::new(m::cos(a), m::sin(a)) * radius
                };
                Some((q, MoveShape::Arc { center: c, ccw }))
            }
        }
    }

    /// The direction of travel at the start of the first move.
    fn start_direction(&self) -> Option<Vec2> {
        let (a, b, arc) = self.get(0)?;
        Some(match arc {
            None => b - a,
            Some((c, ccw, _)) => {
                let t = (a - c).perp();
                if ccw { t } else { -t }
            }
        })
    }
}

/// The shape of a move in the plane, before it gets its height.
#[derive(Debug, Clone, Copy, PartialEq)]
enum MoveShape {
    Line,
    Arc { center: Vec2, ccw: bool },
}

/// The move to `q` with `shape`, from `at`: straight when an arc would be shorter than 1e-6 mm
/// across (and could read as a full turn).
fn to(at: Vec3, q: Vec3, shape: MoveShape) -> (Vec3, Shape) {
    match shape {
        MoveShape::Arc { center, ccw } if (xy(q) - xy(at)).length() > 1e-6 => (
            q,
            Shape::Arc {
                center: Vec3::new(center.x, center.y, q.z),
                normal: UnitVec3::Z,
                ccw,
                turns: 0,
            },
        ),
        _ => (q, Shape::Line),
    }
}

/// The ramp from `pts[0]` at height `top` down to `pts[0].z`, along the path whose moves have
/// `shapes` (`shapes[k]` reaches `pts[k]`): the descending moves, ending on the path, and the
/// moves at depth back along the path to `pts[0]`. Along an arc the ramp is a helix about the
/// arc's centre.
pub fn ramp(pts: &[Vec3], shapes: &[Shape], top: f64, angle: f64) -> Result<(Path, Path), String> {
    let Some(&first) = pts.first() else {
        return Err("an empty chain".to_owned());
    };
    let depth = first.z;
    let (s, c) = m::sin_cos_deg(angle);
    // s and the heights are finite (angles come from validated jobs, heights from the chain).
    if s.is_nan() || s <= 0.0 || top <= depth {
        return Ok((vec![(first, Shape::Line)], vec![]));
    }
    let need = (top - depth) * c / s; // horizontal length of the ramp
    let mv = Moves { pts, shapes };
    let n = mv.count();
    let total: f64 = (0..n).map(|i| mv.len(i)).sum();
    if total <= 1e-9 {
        return Err("the chain has no length to ramp along".to_owned());
    }
    if need / total > MAX_POINTS as f64 {
        return Err(format!(
            "the ramp needs {need:.1} mm of travel along a chain {total:.3} mm long; use a steeper angle"
        ));
    }
    // The ramp and the way back at depth run along the chain's path at or above its start
    // height, which keeps them on or above the chain only where it is no higher than its start:
    // a chain that follows a 3D surface may rise within the ramp's reach.
    let mut reach = 0.0;
    for i in 0..n {
        if reach >= need {
            break;
        }
        if let Some(p) = pts.get(i + 1)
            && p.z > depth + 1e-9
        {
            return Err(format!(
                "the chain rises to z = {:.3} within the ramp's {need:.3} mm from its start at \
                 z = {depth:.3}, so the ramp would cut below the chain; use a plunge entry or a \
                 steeper ramp",
                p.z
            ));
        }
        reach += mv.len(i);
    }
    // Ping-pong along the path: `i` is the vertex the tool is at, `pos` its path coordinate.
    let mut down: Path = Vec::new();
    let mut done = 0.0;
    let (mut i, mut forward, mut pos) = (0usize, true, 0.0);
    let mut at = Vec3::new(first.x, first.y, top);
    let z_at = |d: f64| top - (top - depth) * (d / need).min(1.0);
    loop {
        let (k, j) = if forward {
            if i >= n {
                forward = false;
                continue;
            }
            (i, i + 1)
        } else {
            if i == 0 {
                forward = true;
                continue;
            }
            (i - 1, i - 1)
        };
        let len = mv.len(k);
        if done + len >= need {
            let rest = need - done;
            let Some((q, shape)) = mv.along(k, forward, rest) else {
                break;
            };
            let q = Vec3::new(q.x, q.y, depth);
            down.push(to(at, q, shape));
            pos = if forward { pos + rest } else { pos - rest };
            break;
        }
        let Some((q, shape)) = mv.along(k, forward, len) else {
            break;
        };
        done += len;
        let q = Vec3::new(q.x, q.y, z_at(done));
        down.push(to(at, q, shape));
        at = q;
        pos = if forward { pos + len } else { pos - len };
        i = j;
        if down.len() > MAX_POINTS {
            return Err("the ramp has too many moves".to_owned());
        }
    }
    // Back to the start at depth along the path: the move `pos` lies on, then every move
    // before it, each backwards.
    let mut back: Path = Vec::new();
    let Some(&(mut at, _)) = down.last() else {
        return Ok((down, back));
    };
    let mut acc = 0.0;
    let mut on = 0;
    for k in 0..n {
        let l = mv.len(k);
        if acc + l >= pos - 1e-12 || k + 1 == n {
            on = k;
            break;
        }
        acc += l;
    }
    if pos > 1e-12 {
        for k in (0..=on).rev() {
            let Some((q, shape)) = mv.along(k, false, f64::INFINITY) else {
                continue;
            };
            let q = Vec3::new(q.x, q.y, depth);
            if (xy(q) - xy(at)).length() > 1e-12 {
                back.push(to(at, q, shape));
                at = q;
            }
        }
        if let Some(last) = back.last_mut() {
            last.0 = first; // exactly the start
        }
    }
    Ok((down, back))
}

/// The helix of radius `r` from height `top` down to `pts[0]`, ending there tangent to the
/// path's first move (`shapes` as for [`ramp`]), and the flat circle at depth after it: one IR arc per full turn (start
/// and end coincide in the plane), counter-clockwise about +Z, each ending on the start point.
/// The post writes them as G2/G3 pieces (architecture §6).
pub fn helix(
    pts: &[Vec3],
    shapes: &[Shape],
    top: f64,
    r: f64,
    angle: f64,
) -> Result<(Path, Path), String> {
    let Some(&first) = pts.first() else {
        return Err("a helix needs a chain with a first move".to_owned());
    };
    let Some(dir) = (Moves { pts, shapes }).start_direction() else {
        return Err("a helix needs a chain with a first move".to_owned());
    };
    let depth = first.z;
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
        let (down, back) = ramp(&pts, &[], 1.0, 45.0).unwrap();
        assert_eq!(down.len(), 1);
        assert!((down[0].0 - Vec3::new(4.0, 0.0, -3.0)).length() < 1e-12);
        assert_eq!(back, [(Vec3::new(0.0, 0.0, -3.0), Shape::Line)]);
    }

    #[test]
    fn a_short_cut_is_ramped_back_and_forth_at_the_angle() {
        let pts = [
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(2.0, 0.0, -3.0),
            Vec3::new(2.0, 1.0, -3.0),
        ];
        let (down, back) = ramp(&pts, &[], 1.0, 10.0).unwrap();
        // Every move descends at most at 10°.
        let mut at = Vec3::new(0.0, 0.0, 1.0);
        for (q, _) in &down {
            let run = Vec2::new(q.x - at.x, q.y - at.y).length();
            let drop = at.z - q.z;
            assert!(
                drop <= run * m::sin_cos_deg(10.0).0 / m::sin_cos_deg(10.0).1 + 1e-9,
                "{at} -> {q}"
            );
            at = *q;
        }
        assert_eq!(down.last().unwrap().0.z, -3.0);
        // Ends back at the start at depth, on the path.
        assert_eq!(
            back.last().unwrap_or(down.last().unwrap()).0,
            Vec3::new(0.0, 0.0, -3.0)
        );
        assert!(back.iter().all(|(q, _)| q.z == -3.0));
        // No length at all is an error.
        assert!(ramp(&[pts[0], pts[0]], &[], 1.0, 10.0).is_err());
    }

    #[test]
    fn a_helix_ends_tangent_at_the_start_and_stays_within_its_circle() {
        let pts = [Vec3::new(10.0, 0.0, -2.0), Vec3::new(20.0, 0.0, -2.0)];
        let (down, flat) = helix(&pts, &[], 1.0, 1.5, 5.0).unwrap();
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

    fn arc(cx: f64, cy: f64, ccw: bool) -> Shape {
        Shape::Arc {
            center: Vec3::new(cx, cy, -3.0),
            normal: UnitVec3::Z,
            ccw,
            turns: 0,
        }
    }

    /// The radius about `c` of every point, and the turn (rad) from `a` to `b` about it.
    fn radius(q: Vec3, c: Vec2) -> f64 {
        (xy(q) - c).length()
    }

    /// Along a half circle of radius 10, a ramp is a helix about its centre at the angle,
    /// and back at depth the same arc the other way.
    #[test]
    fn a_ramp_along_an_arc_is_a_helix_on_its_circle() {
        let pts = [Vec3::new(10.0, 0.0, -3.0), Vec3::new(-10.0, 0.0, -3.0)];
        let shapes = [Shape::Line, arc(0.0, 0.0, true)];
        let angle = 20.0;
        let (down, back) = ramp(&pts, &shapes, 1.0, angle).unwrap();
        let (s, c) = m::sin_cos_deg(angle);
        let need = 4.0 * c / s; // 10.99 mm of the 31.4 mm arc
        assert_eq!(down.len(), 1);
        let (q, shape) = down[0];
        assert_eq!(q.z, -3.0);
        assert!((radius(q, Vec2::ZERO) - 10.0).abs() < 1e-12);
        let turn = m::atan2(q.y, q.x);
        assert!((turn * 10.0 - need).abs() < 1e-9, "{turn}");
        assert!(matches!(shape, Shape::Arc { ccw: true, .. }));
        // Back to the start the other way round.
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].0, pts[0]);
        assert!(matches!(back[0].1, Shape::Arc { ccw: false, .. }));
    }

    /// A short arc is ramped back and forth on its circle, each move a helix about the centre
    /// no steeper than the angle; the ramp ends on the circle and comes back to the start.
    #[test]
    fn a_short_arc_is_ramped_back_and_forth_on_its_circle() {
        let q1 = Vec3::new(m::cos(0.3) * 5.0, m::sin(0.3) * 5.0, -3.0);
        let pts = [
            Vec3::new(5.0, 0.0, -3.0),
            q1,
            Vec3::new(q1.x, q1.y + 1.0, -3.0),
        ];
        let shapes = [Shape::Line, arc(0.0, 0.0, true), Shape::Line];
        let (down, back) = ramp(&pts, &shapes, 1.0, 10.0).unwrap();
        let tan = m::sin_cos_deg(10.0).0 / m::sin_cos_deg(10.0).1;
        let mut at = Vec3::new(5.0, 0.0, 1.0);
        for (q, shape) in &down {
            let run = match shape {
                Shape::Arc { center, ccw, .. } => {
                    let c = xy(*center);
                    assert!((radius(*q, c) - radius(at, c)).abs() < 1e-9);
                    let a0 = m::atan2(at.y - c.y, at.x - c.x);
                    let a1 = m::atan2(q.y - c.y, q.x - c.x);
                    let d = if *ccw { a1 - a0 } else { a0 - a1 };
                    d.rem_euclid(TAU) * radius(at, c)
                }
                Shape::Line => (xy(*q) - xy(at)).length(),
            };
            assert!(at.z - q.z <= run * tan + 1e-9, "{at} -> {q}");
            at = *q;
        }
        assert_eq!(at.z, -3.0);
        assert_eq!(back.last().unwrap().0, pts[0]);
        assert!(back.iter().all(|(q, _)| q.z == -3.0));
    }

    /// A helix entry is tangent to a first move that is an arc: its centre lies on the arc's
    /// radius through the start.
    #[test]
    fn a_helix_is_tangent_to_a_first_arc() {
        let pts = [Vec3::new(10.0, 0.0, -2.0), Vec3::new(0.0, 10.0, -2.0)];
        let shapes = [Shape::Line, arc(0.0, 0.0, true)];
        let (down, _) = helix(&pts, &shapes, 1.0, 1.5, 5.0).unwrap();
        // Counter-clockwise about +Z at (10, 0) the arc runs along +y: the helix centre is
        // 1.5 mm to its left.
        let Shape::Arc { center, .. } = down[0].1 else {
            panic!("a helix turn is an arc");
        };
        assert!((xy(center) - Vec2::new(8.5, 0.0)).length() < 1e-12);
    }
}
