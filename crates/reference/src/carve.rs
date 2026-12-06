//! The shape a `vcarve` leaves (M5.37, D79), derived from the job alone: the regions' outlines,
//! the V-bit's angle, the depth limits, flat-bottom mode and the start depth (crates/job's
//! `Vcarve`). The strategy's toolpath is never read.
//!
//! Source: H. Blum, "A transformation for extracting new descriptors of shape" (1967): a region
//! is the union of its maximal discs, and a sharp V-bit of included angle `α` whose tip follows
//! every disc's centre at the depth where the bit is as wide as the disc cuts the union of
//! their cones. Below a point `p` of the region that union reaches `ρ(p) / tan(α/2)` below the
//! start plane, `ρ(p)` the distance from `p` to the outline (each cone lies under the one of the
//! disc further along the ray from `p`'s nearest outline point, so no other cone reaches
//! deeper); above the start plane the cones reach `dist(p, R) / tan(α/2)` outside the outline
//! (the cone of the outline point nearest `p`). The distance to a polygon is the least distance
//! to its segments (de Berg et al., "Computational Geometry", §7.3, the Voronoi diagram of line
//! segments): in a segment's slab on one side an affine function of `p`, near a vertex the
//! distance to the vertex, a cone. The distance field here is the lower envelope of those
//! affine pieces over convex domains, built by clipping convex polygons with half-planes
//! (I. E. Sutherland, G. W. Hodgman, "Reentrant polygon clipping", CACM 17(1), 1974), with each
//! vertex's cone replaced by planar facets on angular sectors: inside the outline facets
//! through the cone's apex and two of its rulings (chords, never shallower than the cone, so
//! the derived part is never larger than the carved one), outside it planes tangent along the
//! sector's middle ruling (never higher than the cone). [`CONE_FACET_TOL`] bounds how far a
//! facet strays from its cone.
//!
//! No medial axis is computed (`geom::medial_axis`, which the strategy follows, is on the
//! crate's `deny_calls`): the shape comes from distances to the drawn outline alone, so a bug in
//! the axis cannot shape both the toolpath and the part it is judged against.

use pathcraft_geom::Vec2;
use pathcraft_geom::m;

/// How far (mm, along the tool axis) the planar facets that model a V-bit's cone at an outline
/// vertex may stray from the cone, always towards removing more (a leftover warning, never a
/// false gouge). The owner's value (D79, issue #397, 2026-12-06): the same as the reference's
/// `LINEAR_TOL` for arcs, well inside the oracle's tolerances. Smaller values give more facets
/// around every vertex (more triangles to verify).
pub const CONE_FACET_TOL: f64 = 1e-3;

/// The most facets one vertex's cone is split into, and the most pieces of one carving
/// (AGENTS.md rule 3: work sized by input is capped).
const MAX_SECTORS: usize = 4096;
pub const MAX_PIECES: usize = 2_000_000;

/// Polygons narrower than this (mm) are dropped as slivers: they collapse when the mesh welds
/// its vertices.
pub(crate) const SLIVER: f64 = 1e-10;

/// An affine function `a·x + b·y + c` of the plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

impl Affine {
    pub const fn constant(c: f64) -> Self {
        Affine { a: 0.0, b: 0.0, c }
    }

    /// `n · (p − o)`.
    pub fn along(n: Vec2, o: Vec2) -> Self {
        Affine {
            a: n.x,
            b: n.y,
            c: -n.dot(o),
        }
    }

    pub fn at(&self, p: Vec2) -> f64 {
        self.a * p.x + self.b * p.y + self.c
    }

    pub fn minus(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a - o.a,
            b: self.b - o.b,
            c: self.c - o.c,
        }
    }

    /// `s · self + t`.
    pub fn scaled(&self, s: f64, t: f64) -> Affine {
        Affine {
            a: self.a * s,
            b: self.b * s,
            c: self.c * s + t,
        }
    }
}

/// The part of the convex polygon `poly` where `h ≥ 0` (Sutherland–Hodgman, one plane).
pub(crate) fn clip(poly: &[Vec2], h: &Affine) -> Vec<Vec2> {
    let n = poly.len();
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..n {
        let (Some(&p), Some(&q)) = (poly.get(i), poly.get((i + 1) % n)) else {
            continue;
        };
        let (fp, fq) = (h.at(p), h.at(q));
        if fp >= 0.0 {
            push_distinct(&mut out, p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let s = fp / (fp - fq);
            if s.is_finite() {
                push_distinct(&mut out, p + (q - p) * s);
            }
        }
    }
    if out.len() > 1
        && out
            .first()
            .zip(out.last())
            .is_some_and(|(a, b)| (*a - *b).length() <= 1e-12)
    {
        out.pop();
    }
    out
}

fn push_distinct(out: &mut Vec<Vec2>, p: Vec2) {
    if out.last().is_none_or(|l| (*l - p).length() > 1e-12) {
        out.push(p);
    }
}

/// Whether the polygon is too thin to keep: fewer than three corners, or every corner within
/// [`SLIVER`] of the line through its two furthest-apart corners.
pub(crate) fn is_sliver(poly: &[Vec2]) -> bool {
    let Some(&p0) = poly.first() else {
        return true;
    };
    if poly.len() < 3 {
        return true;
    }
    // The corner furthest from the first, then the one furthest from it: two corners at
    // least half the polygon's diameter apart.
    let furthest = |from: Vec2| {
        poly.iter()
            .copied()
            .max_by(|a, b| (*a - from).length().total_cmp(&(*b - from).length()))
            .unwrap_or(from)
    };
    let a = furthest(p0);
    let b = furthest(a);
    let len = (b - a).length();
    if len <= SLIVER {
        return true;
    }
    let dir = (b - a) * (1.0 / len);
    poly.iter().all(|&p| dir.cross(p - a).abs() <= SLIVER)
}

/// The signed area of a polygon (counter-clockwise positive), about its first corner.
pub(crate) fn area(poly: &[Vec2]) -> f64 {
    let Some(&o) = poly.first() else {
        return 0.0;
    };
    let n = poly.len();
    let mut s = 0.0;
    for i in 1..n.saturating_sub(1) {
        if let (Some(&p), Some(&q)) = (poly.get(i), poly.get(i + 1)) {
            s += (p - o).cross(q - o);
        }
    }
    s / 2.0
}

/// One affine piece of a distance field: `d` on the convex domain where every half-plane of
/// `domain` is non-negative. `near` is the outline feature it measures from (a segment, or a
/// vertex as a segment of length 0): `d ≥ dist(p, near)` on the domain.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    pub domain: Vec<Affine>,
    pub d: Affine,
    pub near: (Vec2, Vec2),
}

/// The distance from the segment `a`–`b` to the box `lo`–`hi` (0 when they meet).
pub(crate) fn segment_box_distance(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2) -> f64 {
    let inside = |p: Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
    if inside(a) || inside(b) {
        return 0.0;
    }
    let corners = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    // The segment crosses an edge of the box.
    for i in 0..4 {
        let (Some(&c), Some(&d)) = (corners.get(i), corners.get((i + 1) % 4)) else {
            continue;
        };
        if segments_cross(a, b, c, d) {
            return 0.0;
        }
    }
    let to_box = |p: Vec2| {
        let q = Vec2::new(p.x.clamp(lo.x, hi.x), p.y.clamp(lo.y, hi.y));
        (p - q).length()
    };
    let mut best = to_box(a).min(to_box(b));
    for c in corners {
        best = best.min(point_segment_distance(c, a, b));
    }
    best
}

fn segments_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let o = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

pub(crate) fn point_segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let s = if l2 > 0.0 {
        ((p - a).dot(d) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * s)).length()
}

/// The rings with every ring turned so that the region (even-odd) lies on its left: outer
/// boundaries counter-clockwise, holes clockwise. A ring's depth is the number of other rings
/// holding its first corner; rings of regions do not cross.
pub(crate) fn oriented(rings: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    let holds = |ring: &[Vec2], p: Vec2| {
        let n = ring.len();
        let mut inside = false;
        for i in 0..n {
            let (Some(a), Some(b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                continue;
            };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
        inside
    };
    rings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let Some(&p) = r.first() else {
                return r.clone();
            };
            let depth = rings
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != i && holds(o, p))
                .count();
            let ccw = area(r) > 0.0;
            if ccw == (depth % 2 == 0) {
                r.clone()
            } else {
                r.iter().rev().copied().collect()
            }
        })
        .collect()
}

/// Which side of the outline a distance field measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// Inside the regions: the distance to the outline.
    Inside,
    /// Outside them: the distance to the regions.
    Outside,
}

/// The affine pieces of the distance to the outline `rings` (oriented, [`oriented`]) on one
/// `side`, valid up to the distance `reach`: on its domain every piece is at least the true
/// distance, and their lower envelope is the true distance up to [`CONE_FACET_TOL`] (in depth,
/// at `depth_per_mm` mm of depth per mm of distance) wherever it is below `reach`.
pub(crate) fn pieces(
    rings: &[Vec<Vec2>],
    side: Side,
    reach: f64,
    depth_per_mm: f64,
) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    if !(reach > 0.0 && reach.is_finite() && depth_per_mm > 0.0 && depth_per_mm.is_finite()) {
        return Ok(out);
    }
    // The facets' angular step: a chord (inside) or tangent (outside) facet of sweep 2h strays
    // from its cone at distance r by r (1/cos h − 1) or r (1 − cos h), at most CONE_FACET_TOL
    // in depth and in distance.
    let tol = CONE_FACET_TOL / depth_per_mm.max(1.0);
    let cos_min = match side {
        Side::Inside => 1.0 / (1.0 + tol / reach),
        Side::Outside => (1.0 - tol / reach).max(-1.0),
    };
    let max_half = m::acos(cos_min.clamp(-1.0, 1.0)).max(1e-9);
    let sign = match side {
        Side::Inside => 1.0,
        Side::Outside => -1.0,
    };
    for ring in rings {
        // Distinct corners.
        let mut pts: Vec<Vec2> = Vec::with_capacity(ring.len());
        for &p in ring {
            if !p.is_finite() {
                return Err(format!("a carving's outline has the point {p}"));
            }
            if pts.last().is_none_or(|l: &Vec2| (*l - p).length() > 1e-12) {
                pts.push(p);
            }
        }
        while pts.len() > 1
            && pts
                .first()
                .zip(pts.last())
                .is_some_and(|(a, b)| (*a - *b).length() <= 1e-12)
        {
            pts.pop();
        }
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let dir = |i: usize| -> Vec2 {
            let a = pts.get(i % n).copied().unwrap_or_default();
            let b = pts.get((i + 1) % n).copied().unwrap_or_default();
            let d = b - a;
            d * (1.0 / d.length())
        };
        for i in 0..n {
            let a = pts.get(i).copied().unwrap_or_default();
            let b = pts.get((i + 1) % n).copied().unwrap_or_default();
            let t = dir(i);
            // The region's side of the segment is its left.
            let nrm = t.perp() * sign;
            out.push(Piece {
                domain: vec![
                    Affine::along(t, a),
                    Affine::along(-t, b),
                    Affine::along(nrm, a),
                ],
                d: Affine::along(nrm, a),
                near: (a, b),
            });
            if out.len() > MAX_PIECES {
                return Err(format!("a carving needs more than {MAX_PIECES} pieces"));
            }
        }
        for i in 0..n {
            let v = pts.get(i).copied().unwrap_or_default();
            let (t1, t2) = (dir(i + n - 1), dir(i));
            let turn = t1.cross(t2);
            // Inside, a vertex is the nearest point only where the outline turns away from the
            // region (a right turn); outside, where it turns towards it.
            let wanted = match side {
                Side::Inside => turn < 0.0,
                Side::Outside => turn > 0.0,
            };
            // A spike (a turn of 180°) has a wedge of half the plane on both sides.
            let spike = turn.abs() <= 1e-12 && t1.dot(t2) < 0.0;
            if !(wanted || spike) {
                continue;
            }
            // The wedge where v is nearer than the two segments' other points: u·t1 ≥ 0 and
            // u·t2 ≤ 0, on the measured side.
            let r1 = t1.perp() * sign;
            let r2 = t2.perp() * sign;
            let a1 = m::atan2(r1.y, r1.x);
            let mut sweep = m::atan2(r1.cross(r2), r1.dot(r2));
            if spike {
                // From the incoming segment's normal round the end to the outgoing one's.
                sweep = if sign > 0.0 { -m::PI } else { m::PI };
            }
            if sweep.abs() <= 1e-12 {
                continue;
            }
            let k = ((sweep.abs() / (2.0 * max_half)).ceil() as usize).max(1);
            let k = if sweep.abs() >= m::PI - 1e-9 {
                k.max(2)
            } else {
                k
            };
            if k > MAX_SECTORS {
                return Err(format!(
                    "a carving's outline vertex at {v} needs more than {MAX_SECTORS} facets"
                ));
            }
            let step = sweep / k as f64;
            let half = step.abs() / 2.0;
            let ray = |j: usize| {
                let ang = a1 + step * j as f64;
                Vec2::new(m::cos(ang), m::sin(ang))
            };
            for j in 0..k {
                let (u0, u1) = (ray(j), ray(j + 1));
                let mid = {
                    let ang = a1 + step * (j as f64 + 0.5);
                    Vec2::new(m::cos(ang), m::sin(ang))
                };
                // Counter-clockwise of u0 and clockwise of u1 when the sweep runs
                // counter-clockwise; the other way round otherwise.
                let s = step.signum();
                let domain = vec![
                    Affine::along(u0.perp() * s, v),
                    Affine::along(u1.perp() * -s, v),
                    Affine::along(mid, v),
                ];
                let d = match side {
                    Side::Inside => Affine::along(mid * (1.0 / m::cos(half)), v),
                    Side::Outside => Affine::along(mid, v),
                };
                out.push(Piece {
                    domain,
                    d,
                    near: (v, v),
                });
            }
            if out.len() > MAX_PIECES {
                return Err(format!("a carving needs more than {MAX_PIECES} pieces"));
            }
        }
    }
    Ok(out)
}

/// A convex cell of the plane and an affine function on it (`None`: beyond the reach of every
/// piece considered).
pub(crate) type FieldCell = (Vec<Vec2>, Option<Affine>);

/// The lower envelope of `pieces` over the convex polygon `poly` (counter-clockwise): convex
/// cells, each with the least piece there.
pub(crate) fn envelope<'a>(
    poly: &[Vec2],
    pieces: impl IntoIterator<Item = &'a Piece>,
) -> Vec<FieldCell> {
    let mut cells: Vec<FieldCell> = vec![(poly.to_vec(), None)];
    for piece in pieces {
        let mut next: Vec<FieldCell> = Vec::with_capacity(cells.len() + 4);
        for (c, f) in cells {
            // The half-planes where the piece wins: its domain, and below the cell's function.
            let mut planes: Vec<Affine> = piece.domain.clone();
            if let Some(f) = f {
                planes.push(f.minus(&piece.d));
            }
            let mut won = c.clone();
            let mut used = Vec::with_capacity(planes.len());
            for h in &planes {
                // A plane the cell already lies in changes nothing.
                if c.iter().all(|&p| h.at(p) >= 0.0) {
                    continue;
                }
                won = clip(&won, h);
                used.push(*h);
                if won.len() < 3 {
                    break;
                }
            }
            if won.len() < 3 || is_sliver(&won) {
                next.push((c, f));
                continue;
            }
            // The rest of the cell: outside the first plane, inside it and outside the
            // second, and so on: convex pieces.
            let mut rest = c;
            for h in &used {
                let out = clip(&rest, &h.scaled(-1.0, 0.0));
                if out.len() >= 3 && !is_sliver(&out) {
                    next.push((out, f));
                }
                rest = clip(&rest, h);
                if rest.len() < 3 {
                    break;
                }
            }
            next.push((won, Some(piece.d)));
        }
        cells = next;
    }
    cells
}

#[cfg(test)]
mod tests;
