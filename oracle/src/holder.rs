//! The shank and the holder stack as pieces (M6.9; docs/oracle.md §2 step 3, "Shank and
//! holder"): convex solids of revolution about the tool axis, each a closed frustum, that never
//! cut and must not touch stock, part or fixtures.
//!
//! In the tool frame (heights `h` along the axis above the tip, `ρ` the distance from the axis)
//! a frustum from `z0` (radius `r0`) to `z1` (radius `r1`) is the set `z0 ≤ h ≤ z1`,
//! `ρ ≤ r(h)` with `r` linear. The depth of a point in it, its distance to the nearest of the
//! section's edges in its meridian plane,
//! `min(h − z0, z1 − h, (r(h) − ρ) cos φ)` (`φ` the flank's angle to the axis), is concave: two
//! affine terms and an affine term less a convex one. Moving the tip along a line keeps it
//! jointly concave in the point and the tip's place, so the deepest point of a segment or a
//! triangle in the swept piece is a concave maximisation, and the piece shrunk by a depth `d`
//! is again a frustum: the hull of two coaxial discs. This module needs neither a stock model
//! nor a mesh; the tri-dexel and the exact check call it, and a heightmap check can.
//!
//! The pieces of a tool with holder data: the shank, a cylinder of the shank radius from the
//! flute length to the stickout; each holder section; above the last section a cylinder of its
//! top radius up to [`ABOVE`] (the spindle is not modelled, so the stack is continued instead of
//! ending). A tool without holder data has none: its shank is the column without end that the
//! other checks already sweep.
//!
//! Source: concavity of affine compositions and of the minimum of concave functions, S. Boyd
//! and L. Vandenberghe, "Convex Optimization" (2004), §3.2.1–3.2.3; golden-section search,
//! J. Kiefer, "Sequential minimax search for a maximum", Proc. AMS 4 (1953).

use pathcraft_geom::Vec3;
use pathcraft_tool::Tool;

/// How far above the tip the last holder section is continued (mm). The stock, the part and
/// the workpiece-frame fixtures lie within the clearance cylinder, but neither its radius nor
/// a machine-frame fixture is capped, so a solid more than this above the tip is not met by
/// the stack (review of #605, N4: refusing such input is an owner question).
pub(crate) const ABOVE: f64 = 1e5;

/// Most steps of one golden-section search; each shrinks the bracket by 0.618, so 80 steps
/// reach 1e-7 mm on a move of 1e10 mm.
const STEPS: usize = 80;

/// Accuracy of the searches along a move or a segment (mm).
const ACC: f64 = 1e-7;

/// Which piece of the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Shank,
    Holder(usize),
    /// The last holder section continued upward.
    Above,
}

impl Kind {
    /// The name in findings: `shank`, `holder[i]` or `above holder[i]`.
    pub fn name(&self, sections: usize) -> String {
        match self {
            Kind::Shank => "shank".to_owned(),
            Kind::Holder(i) => format!("holder[{i}]"),
            Kind::Above => format!("above holder[{}]", sections.saturating_sub(1)),
        }
    }
}

/// A closed frustum about the tool axis, heights above the tip (module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frustum {
    pub kind: Kind,
    pub z0: f64,
    pub z1: f64,
    pub r0: f64,
    pub r1: f64,
}

impl Frustum {
    /// The larger of its two radii.
    pub fn rmax(&self) -> f64 {
        self.r0.max(self.r1)
    }

    /// The radius change per mm of height.
    fn slope(&self) -> f64 {
        (self.r1 - self.r0) / (self.z1 - self.z0)
    }

    /// `cos φ`, `φ` the flank's angle to the axis.
    fn cos(&self) -> f64 {
        let k = self.slope();
        1.0 / (1.0 + k * k).sqrt()
    }

    /// Its radius at height `h` (extrapolated outside `[z0, z1]`).
    pub fn radius_at(&self, h: f64) -> f64 {
        self.r0 + self.slope() * (h - self.z0)
    }

    /// The depth of a point at height `h` above the tip and `rho` from the axis (module docs);
    /// negative outside.
    pub fn depth(&self, h: f64, rho: f64) -> f64 {
        (h - self.z0)
            .min(self.z1 - h)
            .min((self.radius_at(h) - rho) * self.cos())
    }

    /// The depth of the point `q` with the tip at `tip` and the axis `u` (a unit vector).
    pub fn depth_at(&self, q: Vec3, tip: Vec3, u: Vec3) -> f64 {
        let v = q - tip;
        let h = v.dot(u);
        let rho = (v - u * h).length();
        self.depth(h, rho)
    }

    /// The piece shrunk by `d` (every point at least `d` inside it, by [`Frustum::depth`]): the
    /// discs `(height, radius)` whose hull it is, or `None` when nothing lies `d` inside. A
    /// negative `d` grows it, with each edge of its section moved outward: the points whose
    /// depth is at least `d`, still the hull of two discs. So the depth of a set into the piece
    /// found by bisection on `d` is the concave [`Frustum::depth`] outside the piece too.
    pub fn shrunk(&self, d: f64) -> Option<[(f64, f64); 2]> {
        let (mut lo, mut hi) = (self.z0 + d, self.z1 - d);
        if !(d.is_finite() && lo <= hi) {
            return None;
        }
        let inset = d / self.cos();
        let rad = |h: f64| self.radius_at(h) - inset;
        let k = self.slope();
        // Where the shrunk radius reaches 0, if inside [lo, hi].
        match (rad(lo) >= 0.0, rad(hi) >= 0.0) {
            (true, true) => {}
            (false, false) => return None,
            (false, true) => lo = lo - rad(lo) / k,
            (true, false) => hi = hi - rad(hi) / k,
        }
        Some([(lo, rad(lo).max(0.0)), (hi, rad(hi).max(0.0))])
    }

    /// The piece grown by `g` (mm) on every side: the points whose depth is at least `−g`,
    /// from `z0 − g` to `z1 + g` with each radius `g·√(1+k²)` larger at the new heights (`k`
    /// the flank's slope). It holds every point within `g` of the piece, so it covers a tool
    /// whose tip lies anywhere within `g` of the given one: an arc's chord tolerance (review of
    /// #608, B1). Lowering the tip instead would drop a section's finite top and narrow a
    /// flank that narrows upward. A `g` that is not positive and finite gives the piece.
    pub fn grown(&self, g: f64) -> Frustum {
        if !(g.is_finite() && g > 0.0) {
            return *self;
        }
        match self.shrunk(-g) {
            Some([(z0, r0), (z1, r1)]) => Frustum {
                kind: self.kind,
                z0,
                z1,
                r0,
                r1,
            },
            // Unreachable for a valid piece and a finite g > 0: both grown radii are at least
            // the piece's, since √(1+k²) ≥ |k| (review of #605's arc fix, N2). Not a fallback
            // that is safe for any other input.
            None => *self,
        }
    }

    /// The deepest point of the segment `p..q` in the piece swept while the tip moves from `a`
    /// to `b` at the axis `u`: `(depth, point)`. Concave in both parameters (module docs): a
    /// golden-section search along the segment of one along the move.
    pub fn segment_depth(&self, u: Vec3, a: Vec3, b: Vec3, p: Vec3, q: Vec3) -> (f64, Vec3) {
        let along = |x: Vec3| -> f64 {
            let g = |t: f64| self.depth_at(x, a + (b - a) * t, u);
            max_concave(&g, (b - a).length()).1
        };
        let (s, d) = max_concave(&|s: f64| along(p + (q - p) * s), (q - p).length());
        (d, p + (q - p) * s)
    }
}

impl Frustum {
    /// The largest depth on `[lo, hi]` of the heights above the tip of the concave, piecewise
    /// linear `h ↦ depth(h, rho)` and where: at an end or where two of its three terms meet
    /// (module docs), so exact, with no search. `None` for an empty or non-finite interval.
    fn column_max(&self, lo: f64, hi: f64, rho: f64) -> Option<(f64, f64)> {
        if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
            return None;
        }
        let (k, cos) = (self.slope(), self.cos());
        // The flank term is `c0 + kc·(h − z0)`.
        let (c0, kc) = ((self.r0 - rho) * cos, k * cos);
        let mut cand = [lo, hi, 0.5 * (self.z0 + self.z1), f64::NAN, f64::NAN];
        // h − z0 = c0 + kc (h − z0).
        if (1.0 - kc).abs() > 1e-12 {
            cand[3] = self.z0 + c0 / (1.0 - kc);
        }
        // z1 − h = c0 + kc (h − z0).
        if (1.0 + kc).abs() > 1e-12 {
            cand[4] = (self.z1 - c0 + kc * self.z0) / (1.0 + kc);
        }
        let mut best: Option<(f64, f64)> = None;
        for h in cand {
            if !(h.is_finite() && h >= lo && h <= hi) {
                continue;
            }
            let d = self.depth(h, rho);
            if best.is_none_or(|b| d > b.0) {
                best = Some((d, h));
            }
        }
        best
    }

    /// [`Frustum::segment_depth`] for a vertical segment at the axis +Z: the column over `c`
    /// (its x and y) from height `zlo` to `zhi`, the tip moving from `a` to `b`. The deepest
    /// point of the column at one tip place is [`Frustum::column_max`]'s, exact; its value is
    /// concave in the tip's place (the largest value of a jointly concave function over the
    /// column, Boyd and Vandenberghe §3.2.5), searched along the move as `segment_depth`
    /// searches it. `(depth, point)`; a negative depth outside.
    pub fn column_depth(&self, a: Vec3, b: Vec3, c: Vec3, zlo: f64, zhi: f64) -> (f64, Vec3) {
        let at = |t: f64| -> (f64, f64) {
            let tip = a + (b - a) * t;
            let (dx, dy) = (c.x - tip.x, c.y - tip.y);
            let rho = (dx * dx + dy * dy).sqrt();
            self.column_max(zlo - tip.z, zhi - tip.z, rho)
                .map_or((f64::NEG_INFINITY, zlo), |(d, h)| (d, tip.z + h))
        };
        let (t, d) = max_concave(&|t: f64| at(t).0, (b - a).length());
        (d, Vec3::new(c.x, c.y, at(t).1))
    }

    /// A bound from above on a positive [`Frustum::column_depth`] for a column of horizontal
    /// distance at least `dist` from the move, reaching at most `top` above the lowest tip: no
    /// point of it lies deeper than its height above the piece's bottom, half the piece's
    /// height, or the piece's larger radius less `dist`. (Outside the piece the depth, being
    /// negative, may lie above it; the bound is compared with positive values only.)
    pub fn column_bound(&self, dist: f64, top: f64) -> f64 {
        (top - self.z0)
            .min(0.5 * (self.z1 - self.z0))
            .min(self.rmax() - dist)
    }
}

/// The largest value of the concave `g` on `[0, 1]` and where: `(t, g(t))`, to [`ACC`] over a
/// parameter range of `len` mm, the ends included.
pub(crate) fn max_concave(g: &dyn Fn(f64) -> f64, len: f64) -> (f64, f64) {
    let (g0, g1) = (g(0.0), g(1.0));
    let mut best = if g1 > g0 { (1.0, g1) } else { (0.0, g0) };
    if !(len.is_finite() && len > 0.0) {
        return best;
    }
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    let mut x1 = hi - phi * (hi - lo);
    let mut x2 = lo + phi * (hi - lo);
    let (mut f1, mut f2) = (g(x1), g(x2));
    for _ in 0..STEPS {
        if (hi - lo) * len < ACC {
            break;
        }
        if f1 < f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + phi * (hi - lo);
            f2 = g(x2);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - phi * (hi - lo);
            f1 = g(x1);
        }
    }
    for (t, f) in [(x1, f1), (x2, f2)] {
        if f > best.1 {
            best = (t, f);
        }
    }
    best
}

/// The pieces of `tool` above its flutes, each grown by `grow` (module docs); empty without
/// holder data. `Err` names the field of data the oracle cannot use (the tool's own validation
/// refuses it first; the oracle does not rely on that).
pub(crate) fn pieces(tool: &Tool, grow: f64) -> Result<Vec<Frustum>, String> {
    if tool.holder.is_empty() {
        return Ok(Vec::new());
    }
    let grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
    let fl = tool.flute_length;
    let rs = tool.shank_d / 2.0;
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if !(ok(fl) && ok(rs) && ok(tool.stickout) && tool.stickout >= fl) {
        return Err(format!(
            "tool {}: flute_length {fl}, shank_d {} and stickout {} do not give a shank",
            tool.number, tool.shank_d, tool.stickout
        ));
    }
    let mut out = Vec::new();
    if tool.stickout > fl {
        out.push(Frustum {
            kind: Kind::Shank,
            z0: fl,
            z1: tool.stickout,
            r0: rs + grow,
            r1: rs + grow,
        });
    }
    let mut below = tool.stickout;
    for (i, h) in tool.holder.iter().enumerate() {
        if !(h.z0.is_finite()
            && h.z1.is_finite()
            && h.z0 >= below
            && h.z1 > h.z0
            && h.z1 < ABOVE
            && ok(h.d0)
            && ok(h.d1))
        {
            return Err(format!(
                "tool {}: holder[{i}] (z0 {}, z1 {}, d0 {}, d1 {}) is not a section above the last",
                tool.number, h.z0, h.z1, h.d0, h.d1
            ));
        }
        out.push(Frustum {
            kind: Kind::Holder(i),
            z0: h.z0,
            z1: h.z1,
            r0: h.d0 / 2.0 + grow,
            r1: h.d1 / 2.0 + grow,
        });
        below = h.z1;
    }
    if let Some(last) = tool.holder.last() {
        let r = last.d1 / 2.0 + grow;
        out.push(Frustum {
            kind: Kind::Above,
            z0: last.z1,
            z1: ABOVE,
            r0: r,
            r1: r,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cone() -> Frustum {
        // Narrowing: radius 10 at h = 30 to 5 at h = 40.
        Frustum {
            kind: Kind::Holder(0),
            z0: 30.0,
            z1: 40.0,
            r0: 10.0,
            r1: 5.0,
        }
    }

    #[test]
    fn depth_is_the_distance_to_the_nearest_edge() {
        let f = cone();
        assert!((f.depth(31.0, 0.0) - 1.0).abs() < 1e-12);
        assert!((f.depth(39.0, 0.0) - 1.0).abs() < 1e-12);
        // On the flank at mid height (radius 7.5): 0; 1 mm out across the axis: −cos φ.
        assert!(f.depth(35.0, 7.5).abs() < 1e-12);
        let c = 1.0 / (1.0f64 + 0.25).sqrt();
        assert!((f.depth(35.0, 8.5) + c).abs() < 1e-12);
        // Outside above and below.
        assert!(f.depth(41.0, 0.0) < 0.0 && f.depth(29.0, 0.0) < 0.0);
    }

    #[test]
    fn the_shrunk_piece_holds_exactly_the_points_that_deep() {
        let f = cone();
        for d in [0.0, 0.5, 1.0, 2.0, 3.0] {
            let Some([(h0, q0), (h1, q1)]) = f.shrunk(d) else {
                panic!("{d}: nothing that deep");
            };
            // Its discs' rims lie at depth d (or on the axis where the cone closes).
            for (h, q) in [(h0, q0), (h1, q1)] {
                let dep = f.depth(h, q);
                assert!(dep >= d - 1e-9, "{d}: rim at ({h}, {q}) depth {dep}");
                if q > 1e-9 {
                    assert!((dep - d).abs() < 1e-9, "{d}: rim at ({h}, {q}) depth {dep}");
                }
            }
        }
        // Deeper than the half height: nothing.
        assert!(f.shrunk(5.1).is_none());
    }

    /// Review of #608, B1: a piece grown by `g` is the piece with every depth `g` larger, so it
    /// holds every point within `g` of the piece: above its top, below its foot and beyond a
    /// steep flank that narrows upward, where lowering the tip instead lost them.
    #[test]
    fn the_grown_piece_adds_g_to_every_depth() {
        let steep = Frustum {
            kind: Kind::Holder(0),
            z0: 3.0,
            z1: 15.0,
            r0: 100.0,
            r1: 10.0,
        };
        let g = 0.0125;
        for f in [
            cone(),
            steep,
            Frustum {
                r0: 5.0,
                r1: 10.0,
                ..cone()
            },
        ] {
            let big = f.grown(g);
            assert!((big.z0 - (f.z0 - g)).abs() < 1e-12 && (big.z1 - (f.z1 + g)).abs() < 1e-12);
            for i in 0..=60 {
                let h = f.z0 - 1.0 + (f.z1 - f.z0 + 2.0) * f64::from(i) / 60.0;
                for j in 0..=60 {
                    let rho = 1.2 * f.rmax() * f64::from(j) / 60.0;
                    let (d, e) = (f.depth(h, rho), big.depth(h, rho));
                    assert!((e - (d + g)).abs() < 1e-9, "({h}, {rho}): {d} grown {e}");
                }
            }
            // Lowering the tip by g and widening the radii by g, as before, misses a point
            // just above the top, and on a flank narrowing upward one just beyond it.
            let top = f.z1 + 0.5 * g;
            assert!(big.depth(top, 0.0) > 0.0);
            let lowered = Frustum {
                z0: f.z0 - g,
                z1: f.z1 - g,
                r0: f.r0 + g,
                r1: f.r1 + g,
                ..f
            };
            assert!(lowered.depth(top, 0.0) < 0.0);
        }
        // The steep flank (slope −7.5): 0.05 mm across the axis beyond it at h = 9.
        let rho = steep.radius_at(9.0) + 0.05;
        assert!(steep.grown(g).depth(9.0, rho) > 0.0);
        let lowered = Frustum {
            z0: steep.z0 - g,
            z1: steep.z1 - g,
            r0: steep.r0 + g,
            r1: steep.r1 + g,
            ..steep
        };
        assert!(lowered.depth(9.0, rho) < 0.0);
        // Nothing to grow by: the piece.
        assert_eq!(steep.grown(0.0), steep);
        assert_eq!(steep.grown(f64::NAN), steep);
    }

    #[test]
    fn the_segment_depth_finds_the_deepest_point_of_a_sweep() {
        // A cylinder of radius 10 from 30 to 40, the tip moving along X from 0 to 20; a segment
        // across the move at x = 10, y from −30 to 30, at height 35 above the tip: its deepest
        // points (the axis at the move's middle and around it, |y| ≤ 5) lie 5 mm inside, half
        // the height.
        let f = Frustum {
            kind: Kind::Above,
            z0: 30.0,
            z1: 40.0,
            r0: 10.0,
            r1: 10.0,
        };
        let u = Vec3::new(0.0, 0.0, 1.0);
        let (d, at) = f.segment_depth(
            u,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(10.0, -30.0, 35.0),
            Vec3::new(10.0, 30.0, 35.0),
        );
        assert!(
            (d - 5.0).abs() < 1e-6 && at.y.abs() <= 5.0 + 1e-6,
            "{d} {at:?}"
        );
        // A segment 0.25 mm outside the swept side: depth −0.25.
        let (d, _) = f.segment_depth(
            u,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(-5.0, 10.25, 35.0),
            Vec3::new(25.0, 10.25, 35.0),
        );
        assert!((d + 0.25).abs() < 1e-6, "{d}");
    }

    /// The column depth (#276) is the segment depth of the same vertical segment, by its closed
    /// form at each tip place instead of a second search: narrowing, widening and straight
    /// pieces, columns inside, on the flank, beside and above, moves along and across.
    #[test]
    fn the_column_depth_is_the_segment_depth_of_the_column() {
        let pieces = [
            cone(),
            Frustum {
                kind: Kind::Holder(0),
                z0: 2.0,
                z1: 20.0,
                r0: 2.0,
                r1: 20.0,
            },
            Frustum {
                kind: Kind::Holder(0),
                z0: 2.0,
                z1: 20.0,
                r0: 20.0,
                r1: 20.0,
            },
        ];
        let u = Vec3::new(0.0, 0.0, 1.0);
        let moves = [
            (Vec3::new(0.0, 0.0, -3.0), Vec3::new(30.0, 0.0, -3.0)),
            (Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, -10.0)),
            (Vec3::new(-5.0, 4.0, -1.0), Vec3::new(12.0, -7.0, -6.0)),
        ];
        let mut n = 0;
        for f in &pieces {
            for (a, b) in moves {
                for (x, y) in [
                    (0.0, 0.0),
                    (15.0, 3.0),
                    (7.0, 12.0),
                    (40.0, 0.0),
                    (-3.0, -9.5),
                ] {
                    for (zlo, zhi) in [(-20.0, 0.0), (-2.0, -1.0), (0.0, 30.0), (25.0, 50.0)] {
                        let c = Vec3::new(x, y, 0.0);
                        let (p, q) = (Vec3::new(x, y, zlo), Vec3::new(x, y, zhi));
                        let (want, _) = f.segment_depth(u, a, b, p, q);
                        let (got, at) = f.column_depth(a, b, c, zlo, zhi);
                        assert!(
                            (got - want).abs() < 1e-5,
                            "{f:?} {a:?}->{b:?} at ({x}, {y}) {zlo}..{zhi}: {got} vs {want}"
                        );
                        // Never shallower than the search: the closed form is exact per tip.
                        assert!(got >= want - 1e-9, "{got} vs {want}");
                        assert!(at.z >= zlo - 1e-9 && at.z <= zhi + 1e-9 && at.x == x && at.y == y);
                        // The bound holds where it is used: for a point inside the piece.
                        let dist = crate::tilted::segment_distance(
                            Vec3::new(a.x, a.y, 0.0),
                            Vec3::new(b.x, b.y, 0.0),
                            c,
                            c,
                        );
                        if got > 0.0 {
                            assert!(got <= f.column_bound(dist, zhi - a.z.min(b.z)) + 1e-12);
                        }
                        n += 1;
                    }
                }
            }
        }
        assert_eq!(n, 180);
    }
}
