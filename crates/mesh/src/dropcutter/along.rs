//! The cutter fed along a horizontal line: whether its cutter location stays at or below a
//! height everywhere on a segment (the check a waterline or a raster pass needs between two
//! drop points).
//!
//! Source: the inverse-tool-offset formulation of the drop-cutter (B. K. Choi and R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998), as in the parent
//! module. For one triangle T the cutter location `CL_T(c)` (the highest `p.z − profile(ρ)` over
//! the points of T within the disc around c) is concave in c: its hypograph is the set of tip
//! positions at which the cutter, extended upwards, meets T, the Minkowski sum of T and the
//! reflected cutter, and both are convex. Along a segment it is therefore a concave function of
//! one variable on the stretch where the disc reaches T, and the set of positions where the
//! cutter rises above a height is an interval (the push-cutter's interval of a fibre). Its
//! maximum is found by golden-section search (J. Kiefer, "Sequential minimax search for a
//! maximum", Proc. AMS 4, 1953), certified by the chord bound of a concave function (S. Boyd
//! and L. Vandenberghe, "Convex Optimization", 2004, §3.1) that the parent's edge solve uses.
//! The stretch is the segment's intersection with the triangle's projection grown by the radius:
//! the union of the discs around its corners, the bands along its edges and the triangle itself,
//! each an interval in closed form, whose union is one interval because the set is convex.

use super::Bad;
use super::DropCutter;
use super::DropError;
use super::chord_bound;
use crate::bvh::MAX_COORD;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;

/// Golden-section steps per triangle before the check gives up and reports the best point found
/// (conservatively, as above the height); the bracket is at rounding long before.
const MAX_STEPS: usize = 90;

/// Where a cutter fed along a segment may rise above the height it was checked against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Above {
    /// The position on the segment, from 0 (its start) to 1 (its end).
    pub t: f64,
    /// The cutter location over triangle `triangle` alone at that position: above the height,
    /// or (when the search could not decide within its steps) the highest value it found.
    pub height: f64,
    /// The triangle's index in the mesh.
    pub triangle: usize,
}

impl DropCutter<'_> {
    /// Whether the cutter, fed along the horizontal segment from `a` to `b` (XY), stays at or
    /// below the tip height `limit` everywhere: `None` when the cutter location
    /// ([`DropCutter::drop_at`]) is at most `limit` at every point of the segment (certified per
    /// triangle by the concave bound, so a point between any samples cannot exceed it), else a
    /// point where it may exceed it, the first found in the index's (deterministic) order.
    ///
    /// The certificate holds within the rounding of the closed forms and the bull-nose edge
    /// solve's bound ([`super::EDGE_SOLVE_TOL`]), far below a micrometre. A NaN, infinite or
    /// out-of-range end is a `BadPoint` with index 0 (`a`) or 1 (`b`); a limit that is not
    /// finite is index 2. A drop-cutter built for a tool axis other than +Z is
    /// `UnsupportedAxis` (`unsupported_axis_mode`).
    pub fn above_along(&self, a: Vec2, b: Vec2, limit: f64) -> Result<Option<Above>, DropError> {
        if self.frame.is_some() {
            return Err(DropError::UnsupportedAxis {
                axis: self.axis.get(),
            });
        }
        for (index, p) in [a, b].into_iter().enumerate() {
            if !(p.is_finite() && p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD) {
                return Err(DropError::BadPoint { index });
            }
        }
        if !limit.is_finite() {
            return Err(DropError::BadPoint { index: 2 });
        }
        let nodes = &self.bvh.nodes;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(n) = nodes.get(i) else {
                continue;
            };
            // No cutter location over a box lies above its top less the profile at the
            // segment's distance from it.
            if n.bbox.max.z <= limit {
                continue;
            }
            let rect = [
                Vec2::new(n.bbox.min.x, n.bbox.min.y),
                Vec2::new(n.bbox.max.x, n.bbox.min.y),
                Vec2::new(n.bbox.max.x, n.bbox.max.y),
                Vec2::new(n.bbox.min.x, n.bbox.max.y),
            ];
            let d = seg_poly_dist(a, b, &rect);
            if d > self.reach_radius() || n.bbox.max.z - self.prof(d) <= limit {
                continue;
            }
            if n.count == 0 {
                stack.push(n.first + 1);
                stack.push(n.first);
                continue;
            }
            for s in n.first..n.first.saturating_add(n.count) {
                if let (Some(t), Some(&id)) = (self.bvh.tris.get(s), self.bvh.ids.get(s))
                    && let Some(hit) = self.triangle_along(a, b, t, limit, id)?
                {
                    return Ok(Some(hit));
                }
            }
        }
        Ok(None)
    }

    /// The profile at `rho` clamped into the cutter; 0 (which only weakens a bound) if it has
    /// none.
    fn prof(&self, rho: f64) -> f64 {
        self.cutter
            .profile(rho.clamp(0.0, self.big_r))
            .unwrap_or(0.0)
    }

    /// The radius within which a point counts as in reach: the cutter's, with a slack of
    /// rounding (1e-12 of it), so that a corner `drop_at` touches at ρ = R is not lost to a
    /// distance computed a rounding beyond it.
    fn reach_radius(&self) -> f64 {
        self.big_r * (1.0 + 1e-12)
    }

    /// The contact of triangle `t`'s point nearest to the axis at `c` in the plane, at the
    /// profile of its distance (at most the radius): where rounding puts the disc just off the
    /// triangle, the limit of the cutter location beside that point.
    fn graze(&self, c: Vec2, t: &[Vec3; 3]) -> f64 {
        let mut best: Option<(f64, Vec3)> = None;
        let [t0, t1, t2] = *t;
        for (p, q) in [(t0, t1), (t1, t2), (t2, t0)] {
            let e = q.xy() - p.xy();
            let l2 = e.dot(e);
            let s = if l2 > 0.0 {
                ((c - p.xy()).dot(e) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = p + (q - p) * s;
            let dist = (at.xy() - c).length();
            if best.is_none_or(|(b, _)| dist < b) {
                best = Some((dist, at));
            }
        }
        let (dist, at) = best.unwrap_or((self.big_r, t[0]));
        at.z - self.prof(dist)
    }

    /// [`DropCutter::above_along`] for one triangle.
    fn triangle_along(
        &self,
        a: Vec2,
        b: Vec2,
        t: &[Vec3; 3],
        limit: f64,
        id: usize,
    ) -> Result<Option<Above>, DropError> {
        let zmax = t[0].z.max(t[1].z).max(t[2].z);
        if zmax <= limit {
            return Ok(None);
        }
        let tri = [t[0].xy(), t[1].xy(), t[2].xy()];
        // A point at the radius is within reach, as `drop_at` counts it (ρ ≤ R), with the
        // slack of [`DropCutter::reach_radius`] (#365's re-review).
        let reach_r = self.reach_radius();
        let dist = seg_poly_dist(a, b, &tri);
        if dist > reach_r || zmax - self.prof(dist) <= limit {
            return Ok(None);
        }
        let numerical = |Bad| DropError::Numerical { triangle: id };
        // Inside the reach interval rounding may put the disc just off the triangle (an end
        // of the interval, where the disc only touches it). There the value is the contact of
        // the triangle's nearest point at the rim, the limit of the function's values beside
        // it: no stand-in, so the function stays concave, the chord bound holds and every hit
        // names a real contact (#365's review: a stand-in below the real values is not below
        // them for a narrow cone, whose profile reaches far above its radius).
        let d = b - a;
        // The value at `s` and whether it is a contact the drop-cutter finds there (`false`:
        // a grazing value).
        let g = |s: f64| -> Result<(f64, bool), DropError> {
            let c = a + d * s;
            match self.triangle(c, t, f64::NEG_INFINITY).map_err(numerical)? {
                Some(cand) => Ok((cand.z, true)),
                None => Ok((self.graze(c, t), false)),
            }
        };
        let hit = |s: f64, height: f64| {
            Ok(Some(Above {
                t: s,
                height,
                triangle: id,
            }))
        };
        if d.dot(d) == 0.0 {
            let (h, real) = g(0.0)?;
            return if real && h > limit {
                hit(0.0, h)
            } else {
                Ok(None)
            };
        }
        let Some((lo, hi)) = reach(a, d, &tri, reach_r) else {
            // Rounding put the segment just within the radius by one test and just beyond by
            // the other: the cutter can only graze the triangle's rim there.
            return Ok(None);
        };
        const INV_PHI: f64 = 0.618_033_988_749_894_8;
        // A hit is reported where the value is a contact; a grazing value above the limit
        // only keeps the search going (the contacts beside it are as high, up to rounding).
        let (mut x0, mut x3) = (lo, hi);
        let ((mut f0, r0), (mut f3, r3)) = (g(x0)?, g(x3)?);
        let (mut r0, mut r3) = (r0, r3);
        for (x, f, real) in [(x0, f0, r0), (x3, f3, r3)] {
            if real && f > limit {
                return hit(x, f);
            }
        }
        if x3 - x0 <= 0.0 {
            return if r0 && f0 > limit {
                hit(x0, f0)
            } else {
                Ok(None)
            };
        }
        let mut x1 = x3 - INV_PHI * (x3 - x0);
        let mut x2 = x0 + INV_PHI * (x3 - x0);
        let ((mut f1, mut r1), (mut f2, mut r2)) = (g(x1)?, g(x2)?);
        let mut steps = 0;
        loop {
            for (x, f, real) in [(x1, f1, r1), (x2, f2, r2)] {
                if real && f > limit {
                    return hit(x, f);
                }
            }
            let pts = [(x0, f0), (x1, f1), (x2, f2), (x3, f3)];
            if chord_bound(&pts).max(f0.max(f1).max(f2).max(f3)) <= limit {
                return Ok(None);
            }
            let tiny = x3 - x0 <= 4.0 * f64::EPSILON * x0.abs().max(x3.abs()).max(1.0);
            if tiny || steps >= MAX_STEPS {
                // Undecided within its steps: the best contact found, as `Above` allows ("the
                // highest value it found"); where the bracket holds no contact at all, the
                // cutter only grazes the triangle at its rim, where the drop-cutter finds none.
                let flags = [r0, r1, r2, r3];
                let best = pts
                    .iter()
                    .zip(flags)
                    .filter(|(_, real)| *real)
                    .map(|(p, _)| *p)
                    .fold(None, |acc: Option<(f64, f64)>, p| match acc {
                        Some(b) if b.1 >= p.1 => Some(b),
                        _ => Some(p),
                    });
                return match best {
                    Some((bx, bf)) => hit(bx, bf),
                    None => Ok(None),
                };
            }
            steps += 1;
            if f1 >= f2 {
                (x3, f3, r3) = (x2, f2, r2);
                (x2, f2, r2) = (x1, f1, r1);
                x1 = x3 - INV_PHI * (x3 - x0);
                (f1, r1) = g(x1)?;
            } else {
                (x0, f0, r0) = (x1, f1, r1);
                (x1, f1, r1) = (x2, f2, r2);
                x2 = x0 + INV_PHI * (x3 - x0);
                (f2, r2) = g(x2)?;
            }
        }
    }
}

/// The parameters s ∈ [0, 1] of the points `a + d·s` within `r` of the triangle `tri` (in the
/// plane), or `None`. The set is convex, so it is the hull of the pieces: the discs around the
/// corners, the bands along the edges and the triangle itself.
fn reach(a: Vec2, d: Vec2, tri: &[Vec2; 3], r: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut add = |piece: Option<(f64, f64)>| {
        if let Some((l, h)) = piece
            && l <= h
        {
            lo = lo.min(l);
            hi = hi.max(h);
        }
    };
    let dd = d.dot(d);
    for &v in tri {
        // |a + d s − v|² ≤ r²
        let w = a - v;
        let bq = 2.0 * d.dot(w);
        let cq = w.dot(w) - r * r;
        let disc = bq * bq - 4.0 * dd * cq;
        if disc >= 0.0 {
            let sq = disc.sqrt();
            add(Some(((-bq - sq) / (2.0 * dd), (-bq + sq) / (2.0 * dd))));
        }
    }
    for k in 0..3 {
        let (Some(&p), Some(&q)) = (tri.get(k), tri.get((k + 1) % 3)) else {
            continue;
        };
        let e = q - p;
        let el = e.length();
        if el == 0.0 {
            continue;
        }
        // 0 ≤ (x − p)·e ≤ e·e and |(x − p) × e| ≤ r·|e|, each linear in s.
        let w = a - p;
        let mut piece = Some((f64::NEG_INFINITY, f64::INFINITY));
        for (alpha, beta) in [
            (w.dot(e), d.dot(e)),
            (e.dot(e) - w.dot(e), -d.dot(e)),
            (r * el - e.cross(w), -e.cross(d)),
            (r * el + e.cross(w), e.cross(d)),
        ] {
            piece = clip(piece, alpha, beta);
        }
        add(piece);
    }
    // The triangle itself: on the inner side of each edge.
    let area = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
    if area != 0.0 {
        let sign = area.signum();
        let mut piece = Some((f64::NEG_INFINITY, f64::INFINITY));
        for k in 0..3 {
            let (Some(&p), Some(&q)) = (tri.get(k), tri.get((k + 1) % 3)) else {
                continue;
            };
            let e = q - p;
            piece = clip(piece, sign * e.cross(a - p), sign * e.cross(d));
        }
        add(piece);
    }
    let (lo, hi) = (lo.max(0.0), hi.min(1.0));
    (lo <= hi).then_some((lo, hi))
}

/// The part of `piece` where `alpha + beta·s ≥ 0`.
fn clip(piece: Option<(f64, f64)>, alpha: f64, beta: f64) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = piece?;
    if beta == 0.0 {
        return (alpha >= 0.0).then_some((lo, hi));
    }
    let s = -alpha / beta;
    if beta > 0.0 {
        lo = lo.max(s);
    } else {
        hi = hi.min(s);
    }
    (lo <= hi).then_some((lo, hi))
}

/// The distance in the plane between the segment `a b` and the convex polygon `poly` (0 where
/// they meet).
fn seg_poly_dist(a: Vec2, b: Vec2, poly: &[Vec2]) -> f64 {
    let n = poly.len();
    if inside_convex(a, poly) || inside_convex(b, poly) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for k in 0..n {
        let (Some(&p), Some(&q)) = (poly.get(k), poly.get((k + 1) % n)) else {
            continue;
        };
        if crosses(a, b, p, q) {
            return 0.0;
        }
        best = best
            .min(point_seg(a, p, q))
            .min(point_seg(b, p, q))
            .min(point_seg(p, a, b));
    }
    best
}

/// Whether `p` lies inside or on the convex polygon `poly` (either orientation; a polygon
/// without area holds nothing, its edges answer for it).
fn inside_convex(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let (mut pos, mut neg) = (false, false);
    for k in 0..n {
        let (Some(&a), Some(&b)) = (poly.get(k), poly.get((k + 1) % n)) else {
            return false;
        };
        let c = (b - a).cross(p - a);
        pos |= c > 0.0;
        neg |= c < 0.0;
    }
    pos != neg
}

/// Whether the segments `a b` and `p q` cross at a point inside both (touching is left to the
/// distances, which are 0 there).
fn crosses(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    let d1 = (b - a).cross(p - a);
    let d2 = (b - a).cross(q - a);
    let d3 = (q - p).cross(a - p);
    let d4 = (q - p).cross(b - p);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// The distance from `p` to the segment `a b`.
fn point_seg(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bvh;
    use crate::Mesh;
    use pathcraft_geom::UnitVec3;
    use pathcraft_geom::m;
    use pathcraft_tool::Cutter;

    const CUTTERS: [Cutter; 5] = [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        // The cone kinds (M5.14), convex as the end mills.
        Cutter::Vbit {
            d: 6.0,
            angle: 60.0,
            tip_d: 0.0,
        },
        Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ];

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.next()
        }
    }

    /// A bumpy height field over [-10, 10]², `n` cells a side (an open surface: the check
    /// needs no closed mesh).
    fn terrain(n: usize) -> Mesh {
        let h = |x: f64, y: f64| {
            3.0 / (1.0 + (x * x + y * y) / 20.0) + 0.5 * m::sin(x) * m::cos(0.7 * y)
        };
        let mut vs = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let x = -10.0 + 20.0 * i as f64 / n as f64;
                let y = -10.0 + 20.0 * j as f64 / n as f64;
                vs.push(Vec3::new(x, y, h(x, y)));
            }
        }
        let id = |i: usize, j: usize| (j * (n + 1) + i) as u32;
        let mut ts = Vec::new();
        for j in 0..n {
            for i in 0..n {
                ts.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
                ts.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
            }
        }
        Mesh::new(vs, ts).unwrap()
    }

    /// The highest drop-cutter height over `k + 1` evenly spaced points of the segment.
    fn sampled_max(dc: &DropCutter, a: Vec2, b: Vec2, k: usize) -> f64 {
        (0..=k)
            .map(|i| {
                let p = a + (b - a) * (i as f64 / k as f64);
                dc.drop_at(Vec3::new(p.x, p.y, 0.0))
                    .unwrap()
                    .map_or(f64::NEG_INFINITY, |c| c.tip.z)
            })
            .fold(f64::NEG_INFINITY, f64::max)
    }

    #[test]
    fn a_cleared_segment_has_no_sample_above_the_limit_and_a_hit_is_real() {
        let mesh = terrain(24);
        let bvh = Bvh::new(&mesh).unwrap();
        let mut rng = Rng(0x5eed_a10e);
        for cutter in CUTTERS {
            let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
            let (mut cleared, mut hits) = (0, 0);
            for _ in 0..60 {
                let a = Vec2::new(rng.range(-12.0, 12.0), rng.range(-12.0, 12.0));
                let b = a + Vec2::new(rng.range(-4.0, 4.0), rng.range(-4.0, 4.0));
                let top = sampled_max(&dc, a, b, 400);
                // Limits just below and just above the sampled maximum, and far from it.
                for limit in [top - 0.01, top + 1e-3, top + 0.05, top - 1.0] {
                    if !limit.is_finite() {
                        continue;
                    }
                    match dc.above_along(a, b, limit).unwrap() {
                        None => {
                            cleared += 1;
                            let dense = sampled_max(&dc, a, b, 1500);
                            assert!(
                                dense <= limit + 1e-9,
                                "{cutter:?} {a} {b}: {dense} > {limit}"
                            );
                        }
                        Some(hit) => {
                            hits += 1;
                            assert!((0.0..=1.0).contains(&hit.t));
                            let p = a + (b - a) * hit.t;
                            let at = dc.drop_at(Vec3::new(p.x, p.y, 0.0)).unwrap().unwrap();
                            // The point is above the limit, by the triangle it names and so by
                            // the whole mesh.
                            assert!(hit.height > limit, "{cutter:?}: {hit:?} at {limit}");
                            assert!(at.tip.z >= hit.height - 1e-9, "{at:?} {hit:?}");
                        }
                    }
                    // A limit below the sampled maximum is always a hit.
                    if limit < top {
                        assert!(dc.above_along(a, b, limit).unwrap().is_some());
                    }
                }
            }
            assert!(cleared > 40 && hits > 40, "{cutter:?}: {cleared} {hits}");
        }
    }

    #[test]
    fn a_ball_along_a_line_past_a_sphere_peaks_at_the_closed_form() {
        // A fine hemisphere of radius 10; a ball of radius 3 fed along y = 5: its centre sits
        // on the sphere of radius 13, highest at x = 0, where the centre's height is
        // √(13² − 5²) = 12 and the tip's 9 (less the facets' sag).
        let (n, rings, r) = (256usize, 64usize, 10.0);
        let mut vs = vec![];
        let mut ts = vec![];
        for k in 0..=rings {
            let phi = m::PI / 2.0 * k as f64 / rings as f64;
            for i in 0..n {
                let a = 2.0 * m::PI * i as f64 / n as f64;
                vs.push(Vec3::new(
                    r * m::cos(phi) * m::cos(a),
                    r * m::cos(phi) * m::sin(a),
                    r * m::sin(phi),
                ));
            }
        }
        let id = |k: usize, i: usize| (k * n + i % n) as u32;
        for k in 0..rings {
            for i in 0..n {
                ts.push([id(k, i), id(k, i + 1), id(k + 1, i + 1)]);
                ts.push([id(k, i), id(k + 1, i + 1), id(k + 1, i)]);
            }
        }
        let mesh = Mesh::new(vs, ts).unwrap();
        let bvh = Bvh::new(&mesh).unwrap();
        let dc = DropCutter::new(&bvh, &Cutter::Ball { d: 6.0 }, UnitVec3::Z).unwrap();
        let (a, b) = (Vec2::new(-8.0, 5.0), Vec2::new(8.0, 5.0));
        assert!(dc.above_along(a, b, 9.0).unwrap().is_none());
        let hit = dc.above_along(a, b, 8.99).unwrap().unwrap();
        let x = -8.0 + 16.0 * hit.t;
        assert!(x.abs() < 1.0, "{hit:?}");
    }

    #[test]
    fn bad_input_is_an_error_and_a_point_segment_is_one_drop() {
        let mesh = terrain(4);
        let bvh = Bvh::new(&mesh).unwrap();
        let dc = DropCutter::new(&bvh, &CUTTERS[0], UnitVec3::Z).unwrap();
        let ok = Vec2::new(0.0, 0.0);
        let nan = Vec2::new(f64::NAN, 0.0);
        let far = Vec2::new(2e9, 0.0);
        assert_eq!(
            dc.above_along(nan, ok, 0.0),
            Err(DropError::BadPoint { index: 0 })
        );
        assert_eq!(
            dc.above_along(ok, far, 0.0),
            Err(DropError::BadPoint { index: 1 })
        );
        assert_eq!(
            dc.above_along(ok, ok, f64::INFINITY),
            Err(DropError::BadPoint { index: 2 })
        );
        let h = dc.drop_at(Vec3::ZERO).unwrap().unwrap().tip.z;
        assert!(dc.above_along(ok, ok, h).unwrap().is_none());
        assert!(dc.above_along(ok, ok, h - 1e-6).unwrap().is_some());
    }

    #[test]
    fn reach_is_the_stretch_within_the_radius() {
        let tri = [
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(0.0, 2.0),
        ];
        // Along y = -1 from x = -5 to 5 with radius 1.5: within reach where the distance to the
        // triangle is ≤ 1.5: from the corner disc at (0,0) (x ≥ -√1.25) to the one at (2,0).
        let (lo, hi) = reach(Vec2::new(-5.0, -1.0), Vec2::new(10.0, 0.0), &tri, 1.5).unwrap();
        let x = |s: f64| -5.0 + 10.0 * s;
        assert!((x(lo) + 1.25f64.sqrt()).abs() < 1e-12, "{}", x(lo));
        assert!((x(hi) - 2.0 - 1.25f64.sqrt()).abs() < 1e-12, "{}", x(hi));
        // Through the triangle: all of it within reach of the middle.
        let (lo, hi) = reach(Vec2::new(-5.0, 0.5), Vec2::new(10.0, 0.0), &tri, 0.1).unwrap();
        assert!((x(lo) + 0.1).abs() < 1e-12, "{}", x(lo));
        assert!((x(hi) - 1.5 - 0.1 * 2f64.sqrt()).abs() < 1e-12, "{}", x(hi));
        assert!(reach(Vec2::new(-5.0, -3.0), Vec2::new(10.0, 0.0), &tri, 1.0).is_none());
        assert_eq!(
            seg_poly_dist(Vec2::new(-5.0, -3.0), Vec2::new(5.0, -3.0), &tri),
            3.0
        );
        assert_eq!(
            seg_poly_dist(Vec2::new(-5.0, 0.5), Vec2::new(5.0, 0.5), &tri),
            0.0
        );
    }

    /// #365's review, B1: a narrow V-bit fed past one triangle. Its profile reaches far above
    /// its radius, so the old stand-in at an end of the reach interval stood above the real
    /// values beside it, the sampled function was not concave, and `above_along` certified
    /// the segment below limits the cutter location passes by up to 1 mm. Every limit below the
    /// drop at s = 0.5965 is a hit now, at a point whose drop is above the limit.
    #[test]
    fn a_narrow_cone_past_a_triangle_is_not_certified_below_its_peak() {
        let cutter = Cutter::Vbit {
            d: 2.884_524_018_505_308_7,
            angle: 15.766_634_816_587_537,
            tip_d: 0.0,
        };
        let mesh = Mesh::new(
            vec![
                Vec3::new(
                    7.679_854_012_570_7,
                    14.131_003_181_205_13,
                    -0.159_199_070_171_620_6,
                ),
                Vec3::new(
                    9.366_711_130_475_355,
                    16.900_107_768_836_317,
                    1.188_323_873_254_620_2,
                ),
                Vec3::new(
                    9.225_032_699_719_565,
                    17.331_206_069_991_833,
                    1.046_529_805_661_634_8,
                ),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap();
        let bvh = Bvh::new(&mesh).unwrap();
        let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
        let a = Vec2::new(10.777_290_335_153_495, 14.271_443_893_209_147);
        let b = Vec2::new(6.888_449_921_630_794, 16.179_203_194_678_344);
        let at = a + (b - a) * 0.5965;
        let peak = dc
            .drop_at(Vec3::new(at.x, at.y, 0.0))
            .unwrap()
            .unwrap()
            .tip
            .z;
        assert!((peak - 0.462_02).abs() < 1e-4, "{peak}");
        for k in 0..=100 {
            let limit = peak - 1e-9 - k as f64 * 0.01;
            let hit = dc
                .above_along(a, b, limit)
                .unwrap()
                .unwrap_or_else(|| panic!("certified below {limit}, the peak is {peak}"));
            let p = a + (b - a) * hit.t;
            let there = dc.drop_at(Vec3::new(p.x, p.y, 0.0)).unwrap().unwrap();
            assert!(
                hit.height > limit && there.tip.z >= hit.height - 1e-9,
                "{hit:?} {there:?}"
            );
        }
    }

    /// Property test (#365's review): with the cone cutters, narrow ones too, fed along random
    /// segments past random triangles of every slope (slivers and steep ones included), a
    /// segment `above_along` certifies has no dense sample of `drop_at` above the limit, and a
    /// hit names a point where `drop_at` finds a contact, above the limit.
    #[test]
    fn cones_along_random_segments_agree_with_dense_drops() {
        let mut rng = Rng(0xc0de_a10e_0365);
        let (mut cleared, mut hits) = (0, 0);
        for case in 0..400 {
            let angle = [10.0, 15.766_634_816_587_537, 30.0, 60.0, 90.0, 150.0][case % 6];
            let cutter = if case % 2 == 0 {
                Cutter::Vbit {
                    d: 2.0 + rng.range(0.0, 2.0),
                    angle,
                    tip_d: 0.0,
                }
            } else {
                Cutter::Engraver {
                    d: 3.0,
                    angle,
                    tip_flat: 0.2,
                }
            };
            let t: Vec<Vec3> = (0..3)
                .map(|_| {
                    Vec3::new(
                        rng.range(-3.0, 3.0),
                        rng.range(-3.0, 3.0),
                        rng.range(-2.0, 2.0),
                    )
                })
                .collect();
            let mesh = Mesh::new(t, vec![[0, 1, 2]]).unwrap();
            let bvh = Bvh::new(&mesh).unwrap();
            let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
            let a = Vec2::new(rng.range(-5.0, 5.0), rng.range(-5.0, 5.0));
            let b = a + Vec2::new(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0));
            let top = sampled_max(&dc, a, b, 2000);
            if !top.is_finite() {
                continue;
            }
            for limit in [top - 1.0, top - 0.05, top - 1e-3, top + 1e-3] {
                match dc.above_along(a, b, limit).unwrap() {
                    None => {
                        cleared += 1;
                        assert!(top <= limit + 1e-9, "{cutter:?} {a} {b}: {top} > {limit}");
                    }
                    Some(hit) => {
                        hits += 1;
                        let p = a + (b - a) * hit.t;
                        assert!(hit.height > limit, "{cutter:?}: {hit:?} at {limit}");
                        let there = dc
                            .drop_at(Vec3::new(p.x, p.y, 0.0))
                            .unwrap()
                            .unwrap_or_else(|| panic!("{cutter:?}: a hit without contact {hit:?}"));
                        assert!(there.tip.z >= hit.height - 1e-9, "{there:?} {hit:?}");
                    }
                }
            }
        }
        assert!(cleared > 50 && hits > 300, "{cleared} {hits}");
    }

    /// A cutter that only grazes a triangle (a point segment just beyond its radius from a
    /// corner, within the rounding slack of the reach) has no contact there: `drop_at` finds
    /// none, and `above_along` reports no hit, whatever the limit (#365's re-review: a hit from
    /// a grazing value named a point without contact).
    #[test]
    fn a_point_that_only_grazes_reports_no_hit() {
        let mesh = Mesh::new(
            vec![
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(5.0, 0.0, 2.0),
                Vec3::new(0.0, 5.0, 2.0),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap();
        let bvh = Bvh::new(&mesh).unwrap();
        for cutter in CUTTERS {
            let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
            let r = cutter.diameter() / 2.0;
            let p = Vec2::new(-r * (1.0 + 1e-13), 0.0);
            assert!(
                dc.drop_at(Vec3::new(p.x, p.y, 0.0)).unwrap().is_none(),
                "{cutter:?}"
            );
            for limit in [-100.0, -1.0, 0.0, 1.9] {
                assert_eq!(
                    dc.above_along(p, p, limit).unwrap(),
                    None,
                    "{cutter:?} {limit}"
                );
            }
        }
    }

    /// A corner that rounding puts at the radius (ρ computed ≤ R by `drop_at`) is within reach
    /// for `above_along` too (#365's re-review: an engraver at 178° was certified 0.01 mm below
    /// the drop at the segment's start, the corner rounded beyond R by the reach). Corners at
    /// R in many directions from the start of a segment leading away: wherever `drop_at` at the
    /// start touches the corner, a limit below that drop is a hit.
    #[test]
    fn a_corner_at_the_radius_is_within_reach() {
        let cutters = [
            Cutter::Engraver {
                d: 3.0,
                angle: 178.0,
                tip_flat: 0.2,
            },
            Cutter::Vbit {
                d: 2.0,
                angle: 60.0,
                tip_d: 0.0,
            },
            Cutter::Ball { d: 3.0 },
            Cutter::Flat { d: 3.0 },
        ];
        let mut touched = 0;
        for cutter in cutters {
            let r = cutter.diameter() / 2.0;
            for k in 0..720 {
                let phi = m::PI * k as f64 / 360.0;
                let (sn, cs) = (m::sin(phi), m::cos(phi));
                let corner = Vec2::new(0.3 + r * cs, 0.7 + r * sn);
                // The triangle reaches away from the start; the segment leads the other way.
                let out = Vec2::new(cs, sn);
                let side = Vec2::new(-sn, cs);
                let p1 = corner + out * 4.0 + side * 2.0;
                let p2 = corner + out * 4.0 - side * 2.0;
                let mesh = Mesh::new(
                    vec![
                        Vec3::new(corner.x, corner.y, 3.0),
                        Vec3::new(p1.x, p1.y, 1.0),
                        Vec3::new(p2.x, p2.y, 1.0),
                    ],
                    vec![[0, 1, 2]],
                )
                .unwrap();
                let bvh = Bvh::new(&mesh).unwrap();
                let dc = DropCutter::new(&bvh, &cutter, UnitVec3::Z).unwrap();
                let a = Vec2::new(0.3, 0.7);
                let b = a - out * 2.0;
                let Some(at) = dc.drop_at(Vec3::new(a.x, a.y, 0.0)).unwrap() else {
                    continue;
                };
                touched += 1;
                let limit = at.tip.z - 0.01;
                assert!(
                    dc.above_along(a, b, limit).unwrap().is_some(),
                    "{cutter:?} at {phi}: certified below {limit}, the drop is {}",
                    at.tip.z
                );
            }
        }
        assert!(touched > 1000, "{touched}");
    }
}
