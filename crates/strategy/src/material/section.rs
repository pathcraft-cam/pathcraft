//! The in-process material's section at a height: planar regions.
//!
//! Source: the section of a swept volume is the union of the tool's cross-sections along the
//! path (J. Serra, "Image Analysis and Mathematical Morphology", Academic Press 1982, ch. II,
//! dilation). A line cutting with one radius ρ sweeps the convex hull of the discs at its ends
//! (the stadium); an arc of radius r sweeps the annular sector between the radii max(r − ρ, 0)
//! and r + ρ over its angles, and the discs at its ends. The union of these is built in a
//! balanced tree (`union`), and the stock outline minus it is a labelling of the faces of their
//! planar arrangement (M. de Berg, O. Cheong, M. van Kreveld, M. Overmars, "Computational
//! Geometry: Algorithms and Applications", 3rd ed., Springer 2008, §2.3), built with Z-level's
//! `material::faces_where`.
//!
//! Bounds, each removing less than the tool did, so the regions hold the true section:
//! * each disc becomes the polygon inscribed in it whose edges lie within `tol / 2` of it, and
//!   each annular sector convex trapezoids inside it, as close (`annulus`);
//! * a move whose tip height changes is cut with the radius at its highest point; for a ball or
//!   bull-nose end mill, whose radius changes with the height, it is split first into pieces
//!   whose radii differ by at most `tol` (a flat end mill cuts its full radius at every height
//!   above its tip, so its pieces are only clipped to the tip at or below the height).
//!
//! So for a flat end mill the material lies within `tol` of the true section; for a rounded
//! cutter, within `tol` plus the radius it gains over `tol` of height where its flank is steep.
//! Where face boundaries touch (of the material, or of the swept union's complement in
//! `union`), the arrangement moves them 1e-4 mm apart into the face, well below
//! [`MIN_TOL`](super::MIN_TOL); the material's boundaries are simplified within 1e-5 mm, and its
//! nearly straight vertices left out only where that adds material (`straighten`).

use super::InProcess;
use super::MAX_PIECES;
use super::Path;
use super::cut_paths;
use super::swept_radius;
use super::union::MAX_DEPTH;
use super::union::UnionError;
use super::union::union;
use crate::StrategyError;
use crate::code;
use crate::zlevel::material::SubtractError;
use crate::zlevel::material::faces_where;
use crate::zlevel::material::region_rings;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;

/// The most polygon vertices of all stadiums together, and the arrangement's segment cap.
const MAX_VERTICES: usize = 2_000_000;
const MAX_ARRANGE_SEGMENTS: usize = 4_000_000;
/// The most vertices on half a disc's polygon.
const MAX_HALF: usize = 4096;
/// How far (mm) the material's boundaries are simplified, and nearly straight vertices left out.
const SIMPLIFY: f64 = 1e-5;
/// Moves shorter than this (mm) in the plane cut a disc.
const POINT: f64 = 1e-6;

/// Which of the carried material's columns a section counts (`InProcess::regions_between`):
/// those that hold material between a level and the one above it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Layer {
    pub above: Option<f64>,
}

/// Heights closer than this (mm) are one height to a layer: the carried intervals' ends are
/// sums of rounded numbers.
const LAYER_EPS: f64 = 1e-6;

/// The section at `z`; of the carried material the columns that hold some at `z` or above it,
/// or, with a `layer`, within the layer.
pub(super) fn regions(
    ip: &InProcess,
    axis: UnitVec3,
    z: f64,
    tol: f64,
    layer: Option<Layer>,
) -> Result<Vec<Region>, StrategyError> {
    ip.check_axis(axis)?;
    ip.check_tol("section tolerance", tol)?;
    ip.check_stock()?;
    ip.check_cuts()?;
    if !z.is_finite() {
        return Err(ip.err(
            code::INVALID_VALUE,
            "",
            format!("the in-process material's section height must be a finite number, is {z}"),
        ));
    }
    let stock = ip.stock;
    if z < stock.min.z || z > stock.max.z {
        return Ok(Vec::new());
    }
    let (smin, smax) = (stock.min.xy(), stock.max.xy());
    // The polygons resolve the circles within half the tolerance: the readers look for leftover
    // a tolerance inside a cut's edge (adaptive's `REACH_INSET`, the rest pocket's opening),
    // and a chord's sagitta stays well clear of it.
    let poly_tol = tol / 2.0;
    let mut polys: Vec<Vec<Vec2>> = Vec::new();
    let mut vertices = 0usize;
    for cut in &ip.cuts {
        let (big_r, paths) = cut_paths(cut)?;
        let too_large = |what: String| {
            StrategyError::new(
                code::TOO_LARGE,
                cut.op_pointer.clone(),
                format!("the in-process material at z = {z}: {what}"),
            )
        };
        // Moves farther than the radius from the stock cut nothing in it.
        let near = |p: &Path| {
            let b = p.bbox();
            b.max.x >= smin.x - big_r
                && b.min.x <= smax.x + big_r
                && b.max.y >= smin.y - big_r
                && b.min.y <= smax.y + big_r
        };
        for path in paths.iter().filter(|p| near(p)) {
            let Some(clipped) = path.below(z) else {
                continue;
            };
            let (Some(r_lo), Some(r_hi)) = (
                swept_radius(&cut.tool, (z - clipped.zmax()).max(0.0)),
                swept_radius(&cut.tool, (z - clipped.zmin()).max(0.0)),
            ) else {
                continue;
            };
            let k = pieces(r_hi - r_lo, tol).ok_or_else(|| {
                too_large(format!(
                    "a move would need more than {MAX_PIECES} pieces at this tolerance"
                ))
            })?;
            for i in 0..k {
                let piece = clipped.sub(i as f64 / k as f64, (i + 1) as f64 / k as f64);
                let Some(rho) = swept_radius(&cut.tool, (z - piece.zmax()).max(0.0)) else {
                    continue;
                };
                // A sweep narrower than the polygons resolve is left out (less cut, never more).
                let q = rho;
                if q <= poly_tol {
                    continue;
                }
                for poly in swept(&piece, q, poly_tol).map_err(too_large)? {
                    vertices = vertices.saturating_add(poly.len());
                    if vertices > MAX_VERTICES {
                        return Err(too_large(format!(
                            "the cuts sweep more than {MAX_VERTICES} polygon points; use a \
                             larger tolerance"
                        )));
                    }
                    polys.push(poly);
                }
            }
        }
    }
    // Round stock (D117): the rectangle the plane cuts from the cylinder.
    let rect = match ip.round {
        Some(r) => match r.section(z) {
            Some(corners) => {
                Polyline::new(corners.iter().map(|&p| Vertex::line(p)).collect(), true)
                    .and_then(|outer| Region::new(outer, Vec::new()))
            }
            None => return Ok(Vec::new()),
        },
        None => rect_region(smin, smax),
    }
    .map_err(|e| ip.err(code::INVALID_VALUE, "", e.to_string()))?;
    let geom = |e: GeomError| {
        let c = match e {
            GeomError::TooComplex { .. } | GeomError::TooManyPoints { .. } => code::TOO_LARGE,
            _ => code::INVALID_VALUE,
        };
        ip.err(c, "", format!("the in-process material at z = {z}: {e}"))
    };
    let sub = |e: SubtractError| match e {
        SubtractError::Geom(e) => geom(e),
        SubtractError::Cancelled => crate::cancelled(&ip.op_pointer),
    };
    // Nothing cancels a section of the in-process material (it takes no token).
    let never = Cancel::never();
    let swept = union(&polys, MAX_ARRANGE_SEGMENTS, &never).map_err(|e| match e {
        UnionError::Subtract(e) => sub(e),
        UnionError::TooDeep => ip.err(
            code::TOO_LARGE,
            "",
            format!(
                "the in-process material at z = {z}: the cuts' union needs more than {MAX_DEPTH} \
                 merge levels"
            ),
        ),
    })?;
    let mut rings =
        region_rings(std::slice::from_ref(&rect), MAX_ARRANGE_SEGMENTS).map_err(geom)?;
    rings.extend(swept.rings().iter().cloned());
    // What the other index positions cut (D174): the cells that hold nothing at this height
    // or above it.
    let carried = ip.carried_slices()?;
    let counts = |spans: &[[f64; 2]]| match layer {
        // Material under a gap counts up to the top of its column, as under a heightfield.
        None => spans.last().is_some_and(|s| z <= s[1]),
        Some(l) => spans
            .iter()
            .any(|s| s[1] > z + LAYER_EPS && l.above.is_none_or(|a| s[0] < a - LAYER_EPS)),
    };
    let cleared = carried.as_ref().and_then(|s| s.cleared_where(&counts));
    if let Some(c) = cleared {
        rings.extend(c);
    }
    let keep = |q: Vec2| {
        rect.contains(q)
            && !swept.inside(q)
            && carried.as_ref().is_none_or(|s| counts(s.spans_at(q)))
    };
    let regions =
        faces_where(&rings, &keep, SIMPLIFY, MAX_ARRANGE_SEGMENTS, &never).map_err(sub)?;
    Ok(regions.into_iter().map(straighten).collect())
}

/// The region without the vertices of its boundaries that lie within `SIMPLIFY` of the segment
/// joining their neighbours on the material's outer side (leaving one out only adds material),
/// no two neighbours left out together. The arrangement's simplification keeps a ring's first
/// point, and an all but straight vertex makes offsetting the boundary fail. The region itself
/// where leaving them out would make it invalid.
fn straighten(region: Region) -> Region {
    let ring = |b: &Polyline, outer: bool| -> Option<Polyline> {
        if b.vertices().iter().any(|v| v.bulge != 0.0) {
            return None;
        }
        let pts: Vec<Vec2> = b.vertices().iter().map(|v| v.p).collect();
        // The material lies on the left of the ring's direction where this is +1.
        let left = match b.signed_area() {
            Some(a) if (a > 0.0) == outer => 1.0,
            Some(_) => -1.0,
            None => return None,
        };
        let n = pts.len();
        let mut keep = vec![true; n];
        for i in 0..n {
            let prev = (i + n - 1) % n;
            let (Some(&a), Some(&p), Some(&c)) = (pts.get(prev), pts.get(i), pts.get((i + 1) % n))
            else {
                continue;
            };
            if n - keep.iter().filter(|k| !**k).count() > 3
                && keep.get(prev).copied().unwrap_or(false)
                && (i + 1 < n || keep.first().copied().unwrap_or(false))
                && left * (c - a).cross(p - a) >= 0.0
                && seg_dist(p, a, c) <= SIMPLIFY
                && let Some(k) = keep.get_mut(i)
            {
                *k = false;
            }
        }
        if keep.iter().all(|k| *k) {
            return None;
        }
        let kept = pts
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(p, _)| Vertex::line(*p))
            .collect();
        Polyline::new(kept, true).ok()
    };
    let outer = ring(region.outer(), true);
    let holes: Vec<Option<Polyline>> = region.holes().iter().map(|h| ring(h, false)).collect();
    if outer.is_none() && holes.iter().all(Option::is_none) {
        return region;
    }
    let outer = outer.unwrap_or_else(|| region.outer().clone());
    let holes = holes
        .into_iter()
        .zip(region.holes())
        .map(|(h, old)| h.unwrap_or_else(|| old.clone()))
        .collect();
    Region::new(outer, holes).unwrap_or(region)
}

/// The distance from `p` to the segment from `a` to `b`.
fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// How many pieces a move whose radius changes by `dr` is split into; `None` past the cap.
fn pieces(dr: f64, tol: f64) -> Option<usize> {
    if dr.is_nan() || dr <= tol {
        return Some(1);
    }
    let k = (dr / tol).ceil();
    (k <= MAX_PIECES as f64).then_some(k as usize)
}

/// Convex polygons inside the area a disc of radius `q` sweeps along the move in the plane,
/// whose union lies within `tol` of it: a line's stadium; an arc's annular sector as
/// trapezoids (see [`annulus`]) and the discs at its ends. An error past a cap.
fn swept(path: &Path, q: f64, tol: f64) -> Result<Vec<Vec<Vec2>>, String> {
    let too_fine = || {
        format!(
            "the tool's radius {q} mm needs more than {MAX_HALF} points per half circle at this \
             tolerance"
        )
    };
    match *path {
        Path::Line { a, b } => Ok(vec![stadium(a.xy(), b.xy(), q, tol).ok_or_else(too_fine)?]),
        Path::Arc {
            c, r, a0, sweep, ..
        } => {
            let mut out = annulus(c, r, q, a0, sweep, tol).ok_or_else(|| {
                format!("an arc would need more than {MAX_PIECES} pieces at this tolerance")
            })?;
            for end in [path.at(0.0).xy(), path.at(1.0).xy()] {
                out.push(stadium(end, end, q, tol).ok_or_else(too_fine)?);
            }
            Ok(out)
        }
    }
}

/// The annular sector a disc of radius `q` sweeps when its centre runs along the arc of radius
/// `r` around `c` from angle `a0` through `sweep`: every point at an angle the arc passes and at
/// a distance from `c` between max(r − q, 0) and r + q lies within `q` of the arc's point at that
/// angle. As convex trapezoids between rays from `c` at most `δ` apart: the outer edge is a
/// chord of the outer circle (sagitta at most `tol`), the inner edge a tangent of the inner
/// circle (its ends at most `tol` outside it), or `c` itself where the inner radius is 0. Each
/// trapezoid lies in its wedge between the two circles, so inside the sector; their union
/// lies within `tol` of it. `None` past [`MAX_PIECES`] trapezoids.
fn annulus(c: Vec2, r: f64, q: f64, a0: f64, sweep: f64, tol: f64) -> Option<Vec<Vec<Vec2>>> {
    let outer = r + q;
    let inner = (r - q).max(0.0);
    // Outer chord: outer·(1 − cos(δ/2)) ≤ tol. Inner tangent: inner·(1/cos(δ/2) − 1) ≤ tol,
    // i.e. cos(δ/2) ≥ inner / (inner + tol).
    let half_outer = m::acos((1.0 - tol / outer).clamp(-1.0, 1.0));
    let half_inner = if inner > 0.0 {
        m::acos((inner / (inner + tol)).clamp(-1.0, 1.0))
    } else {
        m::PI
    };
    let half = half_outer.min(half_inner).min(m::PI / 4.0);
    if half.is_nan() || half <= 0.0 {
        return None;
    }
    let n = (sweep.abs() / (2.0 * half)).ceil().max(1.0);
    if n > MAX_PIECES as f64 {
        return None;
    }
    let n = n as usize;
    let d = sweep / n as f64;
    let rim = inner / m::cos(d.abs() / 2.0);
    let at = |ang: f64, rad: f64| c + Vec2::new(m::cos(ang), m::sin(ang)) * rad;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (t0, t1) = (a0 + d * i as f64, a0 + d * (i + 1) as f64);
        let poly = if inner > 0.0 {
            vec![at(t0, rim), at(t0, outer), at(t1, outer), at(t1, rim)]
        } else {
            vec![c, at(t0, outer), at(t1, outer)]
        };
        out.push(poly);
    }
    Some(out)
}

/// The convex polygon inscribed in the stadium of radius `q` around the segment from `a` to `b`
/// (counter-clockwise, its edges within `tol` of the circles); `None` when it needs more than
/// the cap.
fn stadium(a: Vec2, b: Vec2, q: f64, tol: f64) -> Option<Vec<Vec2>> {
    let step = if tol < q {
        2.0 * m::acos(1.0 - tol / q)
    } else {
        m::PI / 2.0
    }
    .min(m::PI / 2.0);
    let n = (m::PI / step).ceil().max(2.0);
    if n > MAX_HALF as f64 {
        return None;
    }
    let n = n as usize;
    let d = b - a;
    let len = d.length();
    let circle = |c: Vec2, from: f64, out: &mut Vec<Vec2>| {
        for i in 0..=n {
            let ang = from + m::PI * i as f64 / n as f64;
            out.push(c + Vec2::new(m::cos(ang), m::sin(ang)) * q);
        }
    };
    let mut out = Vec::with_capacity(2 * n + 2);
    if len <= POINT {
        // A disc: two half circles that share their ends.
        circle(a, 0.0, &mut out);
        out.pop();
        circle(a, m::PI, &mut out);
        out.pop();
    } else {
        let th = m::atan2(d.y, d.x);
        circle(b, th - m::PI / 2.0, &mut out);
        circle(a, th + m::PI / 2.0, &mut out);
    }
    Some(out)
}

/// The stock outline as a region.
fn rect_region(min: Vec2, max: Vec2) -> Result<Region, GeomError> {
    let outer = Polyline::new(
        vec![
            Vertex::line(min),
            Vertex::line(Vec2::new(max.x, min.y)),
            Vertex::line(max),
            Vertex::line(Vec2::new(min.x, max.y)),
        ],
        true,
    )?;
    Region::new(outer, Vec::new())
}
