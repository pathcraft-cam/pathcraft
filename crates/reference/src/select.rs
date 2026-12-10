//! The reference's own reading of an operation's selection (D36): which curves and regions of a
//! drawing it names, and which curves are circles. It is written apart from `strategy::planar`
//! so that a mistake in one shows up as a disagreement, not as a cut and a reference that are
//! wrong together (engine test
//! `the_reference_and_the_strategies_read_every_corpus_selection_alike`).
//!
//! The rules are the job format's (architecture §3, "Geometry selection"): curve indices count
//! every curve of the file in the order it starts there; regions come from the closed curves by
//! even-odd nesting (a curve inside an even number of others bounds a region from outside, the
//! curves directly inside it are its holes), numbered in the order of their outer curves, with
//! holes in curve order, the outer boundary counter-clockwise and the holes clockwise. A circle
//! is a closed curve of arcs on one centre and radius that turns once.
//!
//! Containment is decided exactly on the curves, arcs included: a horizontal ray from a point
//! crosses each line and each y-monotone piece of an arc at most once, found in closed form,
//! counted with the half-open rule so that vertices on the ray count correctly. Curves that
//! cross or touch are refused by the strategies (`job.run` fails before verification); for a
//! hand-written program checked with `gcode.verify`, the nesting below still reads them by
//! even-odd crossing count, which is well defined.
//!
//! Source: the crossing-number point-in-polygon test (E. Haines, "Point in Polygon Strategies",
//! Graphics Gems IV, 1994), extended to circular arcs by intersecting the ray with the arc's
//! circle and keeping the crossings within its sweep; the bulge convention of DXF `LWPOLYLINE`
//! (AutoCAD DXF Reference, group code 42: the tangent of a quarter of the arc's included angle).

use crate::Error;
use crate::code;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_job::Overlaps;
use pathcraft_job::Selection;

/// Arcs whose centres and radii agree this closely (mm) belong to one circle.
const CIRCLE_TOL: f64 = 1e-6;

/// A region: its outer boundary (counter-clockwise) and holes (clockwise).
#[derive(Debug, Clone, PartialEq)]
pub struct RegionRef {
    pub outer: Polyline,
    pub holes: Vec<Polyline>,
}

/// One segment's circle: centre, radius and signed sweep (rad, counter-clockwise positive),
/// from the bulge `b = tan(θ/4)` of the chord `a → c`.
pub(crate) fn arc_of(a: Vec2, c: Vec2, bulge: f64) -> Option<(Vec2, f64, f64)> {
    if bulge == 0.0 {
        return None;
    }
    let chord = c - a;
    let d = chord.length();
    if !(d > 0.0 && d.is_finite()) {
        return None;
    }
    let theta = 4.0 * m::atan(bulge);
    // Half the included angle; the centre sits r·cos(θ/2) from the chord's middle, on the left
    // of a → c for a counter-clockwise arc.
    let half = theta / 2.0;
    let r = d / (2.0 * m::sin(half.abs()));
    let left = Vec2::new(-chord.y / d, chord.x / d);
    let off = r * m::cos(half) * theta.signum();
    let mid = Vec2::new((a.x + c.x) / 2.0, (a.y + c.y) / 2.0);
    Some((mid + left * off, r, theta))
}

/// The curve's segments as `(start, end, bulge)`.
fn segments(c: &Polyline) -> Vec<(Vec2, Vec2, f64)> {
    let v = c.vertices();
    let n = v.len();
    let count = if c.is_closed() {
        n
    } else {
        n.saturating_sub(1)
    };
    (0..count)
        .filter_map(|i| {
            let a = v.get(i)?;
            let b = v.get((i + 1) % n)?;
            Some((a.p, b.p, a.bulge))
        })
        .collect()
}

/// Crossings of the ray `y = p.y`, `x > p.x` with one y-monotone piece from `a` to `b`, counted
/// half-open in y (a piece crosses when exactly one end lies above the ray), so that a ray
/// through a vertex shared by two pieces counts it once or not at all, as it should. `x_at`
/// gives the piece's x at a height between its ends.
fn piece_crosses(p: Vec2, a: Vec2, b: Vec2, x_at: &dyn Fn(f64) -> f64) -> bool {
    (a.y > p.y) != (b.y > p.y) && x_at(p.y) > p.x
}

/// Crossings of the ray from `p` with one segment. An arc is cut into pieces that are monotone
/// in y (at the top and bottom of its circle) and each piece is treated like a line.
fn crossings(p: Vec2, a: Vec2, b: Vec2, bulge: f64) -> usize {
    let Some((c, r, sweep)) = arc_of(a, b, bulge) else {
        let x_at = |y: f64| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x);
        return usize::from(piece_crosses(p, a, b, &x_at));
    };
    let a0 = m::atan2(a.y - c.y, a.x - c.x);
    // Angles, along the sweep, of the circle's top and bottom (π/2 + kπ) inside it.
    let mut cuts = Vec::new();
    let step = if sweep >= 0.0 { m::PI } else { -m::PI };
    let half = m::PI / 2.0;
    // The first top or bottom at or after a0 in the sweep's direction.
    let k0 = if sweep >= 0.0 {
        ((a0 - half) / m::PI).floor() + 1.0
    } else {
        ((a0 - half) / m::PI).ceil() - 1.0
    };
    let mut t = half + k0 * m::PI;
    while (t - a0) * sweep.signum() < sweep.abs() && cuts.len() < 4 {
        if (t - a0).abs() > 0.0 {
            cuts.push(t);
        }
        t += step;
    }
    let at = |ang: f64| c + Vec2::new(m::cos(ang), m::sin(ang)) * r;
    let mut ends = vec![a];
    let mut mids = Vec::new();
    let mut prev = a0;
    for &t in &cuts {
        ends.push(at(t));
        mids.push((prev + t) / 2.0);
        prev = t;
    }
    ends.push(b);
    mids.push((prev + a0 + sweep) / 2.0);
    let mut n = 0;
    for (k, mid) in mids.iter().enumerate() {
        let (Some(&s), Some(&e)) = (ends.get(k), ends.get(k + 1)) else {
            continue;
        };
        // The piece lies on the circle's right half when its middle does.
        let side = if m::cos(*mid) >= 0.0 { 1.0 } else { -1.0 };
        let x_at = |y: f64| {
            let dy = y - c.y;
            c.x + side * (r * r - dy * dy).max(0.0).sqrt()
        };
        n += usize::from(piece_crosses(p, s, e, &x_at));
    }
    n
}

/// Is `p` inside the closed curve `c` (even-odd)? `p` must not lie on it.
pub(crate) fn inside(c: &Polyline, p: Vec2) -> bool {
    let n: usize = segments(c)
        .into_iter()
        .map(|(a, b, bulge)| crossings(p, a, b, bulge))
        .sum();
    n % 2 == 1
}

fn signed_area(c: &Polyline) -> f64 {
    c.signed_area().unwrap_or(0.0)
}

fn oriented(c: &Polyline, ccw: bool) -> Polyline {
    if (signed_area(c) > 0.0) == ccw {
        c.clone()
    } else {
        c.reversed()
    }
}

/// Regions of the closed curves `loops` (with their curve indices `idx`) by even-odd nesting.
pub(crate) fn nest(loops: &[&Polyline], idx: &[usize], at: &str) -> Result<Vec<RegionRef>, Error> {
    let probes: Vec<Option<Vec2>> = loops
        .iter()
        .map(|l| l.vertices().first().map(|v| v.p))
        .collect();
    nest_probed(loops, idx, &probes, at)
}

/// [`nest`] with the point each loop is tested at (its first vertex there; under `join` a
/// point no other loop passes through, since union loops may share a vertex).
fn nest_probed(
    loops: &[&Polyline],
    idx: &[usize],
    probes: &[Option<Vec2>],
    at: &str,
) -> Result<Vec<RegionRef>, Error> {
    let areas: Vec<f64> = loops.iter().map(|l| signed_area(l).abs()).collect();
    if let Some(k) = areas.iter().position(|a| !(a.is_finite() && *a > 0.0)) {
        return Err(Error::new(
            code::INVALID_VALUE,
            format!("{at}/geometry"),
            format!(
                "contour {} encloses no area",
                idx.get(k).copied().unwrap_or(k).saturating_add(1)
            ),
        ));
    }
    let n = loops.len();
    let mut depth = vec![0usize; n];
    let mut parent: Vec<Option<usize>> = vec![None; n];
    for i in 0..loops.len() {
        let Some(probe) = probes.get(i).copied().flatten() else {
            continue;
        };
        for (j, o) in loops.iter().enumerate() {
            if i == j || !inside(o, probe) {
                continue;
            }
            if let Some(d) = depth.get_mut(i) {
                *d += 1;
            }
            let tighter = match parent.get(i).copied().flatten() {
                None => true,
                Some(q) => areas.get(j) < areas.get(q),
            };
            if tighter && let Some(slot) = parent.get_mut(i) {
                *slot = Some(j);
            }
        }
    }
    let mut out = Vec::new();
    for (i, l) in loops.iter().enumerate() {
        if depth.get(i).is_some_and(|d| d % 2 == 0) {
            let holes = (0..n)
                .filter(|&h| {
                    depth.get(h).is_some_and(|d| d % 2 == 1) && parent.get(h) == Some(&Some(i))
                })
                .filter_map(|h| loops.get(h).map(|c| oriented(c, false)))
                .collect();
            out.push(RegionRef {
                outer: oriented(l, true),
                holes,
            });
        }
    }
    Ok(out)
}

/// The selected curves with their indices; `at` is the operation's JSON pointer.
pub fn curves<'a>(
    all: &'a [Polyline],
    select: &Selection,
    at: &str,
) -> Result<Vec<(usize, &'a Polyline)>, Error> {
    let sel = format!("{at}/geometry/select");
    match select {
        Selection::All => Ok(all.iter().enumerate().collect()),
        Selection::Curves(ids) => {
            let mut out = Vec::with_capacity(ids.len());
            for (k, &i) in ids.iter().enumerate() {
                let i = i as usize;
                let c = all.get(i).ok_or_else(|| {
                    Error::new(
                        code::INVALID_VALUE,
                        format!("{sel}/curves/{k}"),
                        format!(
                            "the drawing has {} curves (0 to {})",
                            all.len(),
                            all.len().saturating_sub(1)
                        ),
                    )
                })?;
                out.push((i, c));
            }
            Ok(out)
        }
        Selection::Regions(_) => {
            // The curves that bound the selected regions, each once, in curve order.
            let mut picked = vec![false; all.len()];
            for r in regions(all, select, at)? {
                for b in std::iter::once(&r.outer).chain(&r.holes) {
                    let rev = b.reversed();
                    if let Some(i) = all.iter().position(|c| c == b || *c == rev)
                        && let Some(p) = picked.get_mut(i)
                    {
                        *p = true;
                    }
                }
            }
            Ok(all
                .iter()
                .enumerate()
                .filter(|(i, _)| picked.get(*i) == Some(&true))
                .collect())
        }
        Selection::Faces(_) | Selection::Edges(_) => Err(Error::new(
            code::UNSUPPORTED,
            sel,
            "faces and edges select 3D parts",
        )),
    }
}

/// The selected regions; `at` is the operation's JSON pointer. Closed curves that cross or touch
/// are read by even-odd nesting (`overlaps` `refuse`, the default).
pub fn regions(all: &[Polyline], select: &Selection, at: &str) -> Result<Vec<RegionRef>, Error> {
    regions_with(all, select, Overlaps::Refuse, at)
}

/// The selected regions under `overlaps`: with `join` (D97), closed curves that cross, overlap
/// or touch are read as their union first (module `join`).
pub fn regions_with(
    all: &[Polyline],
    select: &Selection,
    overlaps: Overlaps,
    at: &str,
) -> Result<Vec<RegionRef>, Error> {
    let sel = format!("{at}/geometry/select");
    fn closed(list: Vec<(usize, &Polyline)>) -> (Vec<usize>, Vec<&Polyline>) {
        list.into_iter().filter(|(_, c)| c.is_closed()).unzip()
    }
    let nest = |loops: &[&Polyline], idx: &[usize]| -> Result<Vec<RegionRef>, Error> {
        match overlaps {
            Overlaps::Refuse => nest(loops, idx, at),
            Overlaps::Join => {
                let joined = crate::join::join(loops, idx, at)?;
                let (idx, loops): (Vec<usize>, Vec<&Polyline>) =
                    joined.iter().map(|(i, c)| (*i, c)).unzip();
                let probes: Vec<Option<Vec2>> =
                    loops.iter().map(|c| crate::join::probe(c)).collect();
                nest_probed(&loops, &idx, &probes, at)
            }
        }
    };
    match select {
        Selection::All => {
            let (idx, loops) = closed(all.iter().enumerate().collect());
            nest(&loops, &idx)
        }
        Selection::Curves(_) => {
            let chosen = curves(all, select, at)?;
            if let Some((k, (i, _))) = chosen.iter().enumerate().find(|(_, (_, c))| !c.is_closed())
            {
                return Err(Error::new(
                    code::INVALID_VALUE,
                    format!("{sel}/curves/{k}"),
                    format!(
                        "contour {} is open; regions need closed contours",
                        i.saturating_add(1)
                    ),
                ));
            }
            let (idx, loops) = closed(chosen);
            nest(&loops, &idx)
        }
        Selection::Regions(ids) => {
            let (idx, loops) = closed(all.iter().enumerate().collect());
            let every = nest(&loops, &idx)?;
            let mut out = Vec::with_capacity(ids.len());
            for (k, &i) in ids.iter().enumerate() {
                let r = every.get(i as usize).cloned().ok_or_else(|| {
                    Error::new(
                        code::INVALID_VALUE,
                        format!("{sel}/regions/{k}"),
                        format!("the drawing has {} regions", every.len()),
                    )
                })?;
                out.push(r);
            }
            Ok(out)
        }
        Selection::Faces(_) | Selection::Edges(_) => Err(Error::new(
            code::UNSUPPORTED,
            sel,
            "faces and edges select 3D parts",
        )),
    }
}

/// The groups of curves that `overlaps: join` reads as one outline (D97), each in curve order
/// and the groups in the order of their lowest index: what the `curves_joined` diagnostic names.
/// The closed curves read are those [`regions_with`] reads.
pub fn joined_groups(
    all: &[Polyline],
    select: &Selection,
    at: &str,
) -> Result<Vec<Vec<usize>>, Error> {
    let (idx, loops): (Vec<usize>, Vec<&Polyline>) = match select {
        Selection::Curves(_) => curves(all, select, at)?
            .into_iter()
            .filter(|(_, c)| c.is_closed())
            .unzip(),
        Selection::Faces(_) | Selection::Edges(_) => {
            return Err(Error::new(
                code::UNSUPPORTED,
                format!("{at}/geometry/select"),
                "faces and edges select 3D parts",
            ));
        }
        Selection::All | Selection::Regions(_) => all
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_closed())
            .unzip(),
    };
    crate::join::joined(&loops, &idx, at)
}

/// Centre and diameter when `c` is a full circle: closed, every segment an arc on one centre and
/// radius, turning once in one direction.
pub fn circle(c: &Polyline) -> Option<(Vec2, f64)> {
    if !c.is_closed() {
        return None;
    }
    let mut first: Option<(Vec2, f64)> = None;
    let mut turn = 0.0;
    for (a, b, bulge) in segments(c) {
        let (centre, r, sweep) = arc_of(a, b, bulge)?;
        if let Some((c0, r0)) = first {
            if (centre - c0).length() > CIRCLE_TOL || (r - r0).abs() > CIRCLE_TOL {
                return None;
            }
        } else {
            first = Some((centre, r));
        }
        turn += sweep;
    }
    let (centre, r) = first?;
    ((turn.abs() - 2.0 * m::PI).abs() <= 1e-9).then_some((centre, 2.0 * r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Vertex;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn poly(pts: &[(f64, f64, f64)]) -> Polyline {
        Polyline::new(
            pts.iter()
                .map(|&(x, y, b)| Vertex::arc(v(x, y), b))
                .collect(),
            true,
        )
        .unwrap()
    }

    /// A circle of radius `r` about `(cx, cy)` as two half arcs, starting on its left.
    fn round(cx: f64, cy: f64, r: f64) -> Polyline {
        poly(&[(cx - r, cy, 1.0), (cx + r, cy, 1.0)])
    }

    fn square(x0: f64, y0: f64, s: f64) -> Polyline {
        poly(&[
            (x0, y0, 0.0),
            (x0 + s, y0, 0.0),
            (x0 + s, y0 + s, 0.0),
            (x0, y0 + s, 0.0),
        ])
    }

    #[test]
    fn points_inside_curves_with_arcs_including_rays_through_vertices_and_tops() {
        let c = round(0.0, 0.0, 5.0);
        // Rays through both arc end points (y = 0), through the top and bottom of the circle,
        // and at ordinary heights.
        for (p, want) in [
            (v(0.0, 0.0), true),
            (v(-6.0, 0.0), false),
            (v(4.9, 0.0), true),
            (v(0.0, 4.999), true),
            (v(0.0, 5.0001), false),
            (v(-10.0, 5.0), false),
            (v(-10.0, -5.0), false),
            (v(3.0, 3.0), true),
            (v(3.6, 3.6), false),
        ] {
            assert_eq!(inside(&c, p), want, "{p:?}");
            assert_eq!(inside(&c.reversed(), p), want, "{p:?} reversed");
        }
        // A slot: lines and arcs, a ray along the y of its line ends.
        let slot = poly(&[
            (0.0, -1.0, 0.0),
            (4.0, -1.0, 1.0),
            (4.0, 1.0, 0.0),
            (0.0, 1.0, 1.0),
        ]);
        for (p, want) in [
            (v(2.0, 0.0), true),
            (v(-1.5, 0.0), false),
            (v(-0.5, 0.0), true),
            (v(5.5, 0.0), false),
            (v(-3.0, 1.0), false),
            (v(-3.0, -1.0), false),
            (v(2.0, 1.5), false),
        ] {
            assert_eq!(inside(&slot, p), want, "slot {p:?}");
        }
    }

    #[test]
    fn nesting_makes_regions_holes_and_islands_in_curve_order() {
        let curves = vec![
            square(0.0, 0.0, 100.0),  // 0: outer
            round(30.0, 30.0, 10.0),  // 1: hole of 0
            round(30.0, 30.0, 4.0),   // 2: island in 1
            square(60.0, 60.0, 20.0), // 3: hole of 0
            square(200.0, 0.0, 10.0), // 4: separate region
        ];
        let r = regions(&curves, &Selection::All, "/op").unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].outer, curves[0]);
        assert_eq!(r[0].holes.len(), 2);
        assert!(signed_area(&r[0].holes[0]) < 0.0 && signed_area(&r[0].holes[1]) < 0.0);
        assert!(signed_area(&r[1].outer) > 0.0);
        assert!(circle(&r[1].outer).is_some_and(|(c, d)| (c - v(30.0, 30.0)).length() < 1e-9
            && (d - 8.0).abs() < 1e-9));
        assert_eq!(r[2].outer, curves[4]);
        // Curves bounding region 0, and a bad index.
        let b = curves_of(&curves, &Selection::Regions(vec![0]));
        assert_eq!(b, vec![0, 1, 3]);
        assert!(regions(&curves, &Selection::Regions(vec![7]), "/op").is_err());
        assert!(regions(&curves, &Selection::Curves(vec![9]), "/op").is_err());
    }

    fn curves_of(all: &[Polyline], sel: &Selection) -> Vec<usize> {
        curves(all, sel, "/op")
            .unwrap()
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn circles_are_full_turns_of_one_centre_and_radius() {
        assert!(circle(&round(1.0, 2.0, 3.0)).is_some_and(|(_, d)| (d - 6.0).abs() < 1e-12));
        assert!(circle(&round(1.0, 2.0, 3.0).reversed()).is_some());
        let slot = poly(&[
            (0.0, -1.0, 0.0),
            (4.0, -1.0, 1.0),
            (4.0, 1.0, 0.0),
            (0.0, 1.0, 1.0),
        ]);
        assert!(circle(&slot).is_none());
        let open = Polyline::new(
            vec![Vertex::arc(v(1.0, 0.0), 1.0), Vertex::line(v(-1.0, 0.0))],
            false,
        )
        .unwrap();
        assert!(circle(&open).is_none());
    }
}
