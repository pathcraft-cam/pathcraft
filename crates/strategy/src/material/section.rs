//! The in-process material's section at a height: planar regions.
//!
//! Source: the section of a swept volume is the union of the tool's cross-sections along the
//! path (J. Serra, "Image Analysis and Mathematical Morphology", Academic Press 1982, ch. II,
//! dilation). A piece of a move cutting with one radius ρ sweeps the convex hull of the discs at
//! its ends (the stadium); the stock outline minus the union of the stadiums is a labelling of
//! the faces of their planar arrangement (M. de Berg, O. Cheong, M. van Kreveld, M. Overmars,
//! "Computational Geometry: Algorithms and Applications", 3rd ed., Springer 2008, §2.3), built
//! with Z-level's `material::subtract`.
//!
//! Bounds, each removing less than the tool did, so the regions hold the true section:
//! * an arc becomes chords with a sagitta of at most `tol / 2`, and each chord cuts with the
//!   radius less its sagitta (every point of the chord lies that close to the arc);
//! * each disc becomes the polygon inscribed in it whose edges lie within `tol / 2` of it;
//! * a move whose tip height changes is cut with the radius at its highest point; for a ball or
//!   bull-nose end mill, whose radius changes with the height, it is split first into pieces
//!   whose radii differ by at most `tol` (a flat end mill cuts its full radius at every height
//!   above its tip, so its pieces are only clipped to the tip at or below the height).
//!
//! So for a flat end mill the material lies within `tol` of the true section; for a rounded
//! cutter, within `tol` plus the radius it gains over `tol` of height where its flank is steep.
//! Where face boundaries touch, the arrangement moves them 1e-4 mm into the material, well
//! below [`MIN_TOL`](super::MIN_TOL).

use super::InProcess;
use super::MAX_PIECES;
use super::Path;
use super::cut_paths;
use super::swept_radius;
use crate::StrategyError;
use crate::code;
use crate::zlevel::material::SubtractError;
use crate::zlevel::material::subtract;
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
/// Moves shorter than this (mm) in the plane cut a disc.
const POINT: f64 = 1e-6;

pub(super) fn regions_at(
    ip: &InProcess,
    axis: UnitVec3,
    z: f64,
    tol: f64,
) -> Result<Vec<Region>, StrategyError> {
    ip.check_axis(axis)?;
    ip.check_tol("section tolerance", tol)?;
    ip.check_stock()?;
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
    let half = tol / 2.0;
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
                let (chords, sagitta) = chords(&piece, half).ok_or_else(|| {
                    too_large(format!(
                        "an arc would need more than {MAX_PIECES} chords at this tolerance"
                    ))
                })?;
                let q = rho - sagitta;
                // A sweep narrower than the polygons resolve is left out (less cut, never more).
                if q <= half {
                    continue;
                }
                for (a, b) in chords {
                    let poly = stadium(a, b, q, half).ok_or_else(|| {
                        too_large(format!(
                            "the tool's radius {q} mm needs more than {MAX_HALF} points per half \
                             circle at this tolerance"
                        ))
                    })?;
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
    let rect =
        rect_region(smin, smax).map_err(|e| ip.err(code::INVALID_VALUE, "", e.to_string()))?;
    // Nothing cancels a section of the in-process material (it takes no token).
    subtract(&[rect], &polys, &[], MAX_ARRANGE_SEGMENTS, &Cancel::never()).map_err(|e| match e {
        SubtractError::Geom(e) => {
            let c = match e {
                GeomError::TooComplex { .. } | GeomError::TooManyPoints { .. } => code::TOO_LARGE,
                _ => code::INVALID_VALUE,
            };
            ip.err(c, "", format!("the in-process material at z = {z}: {e}"))
        }
        SubtractError::Cancelled => crate::cancelled(&ip.op_pointer),
    })
}

/// How many pieces a move whose radius changes by `dr` is split into; `None` past the cap.
fn pieces(dr: f64, tol: f64) -> Option<usize> {
    if dr.is_nan() || dr <= tol {
        return Some(1);
    }
    let k = (dr / tol).ceil();
    (k <= MAX_PIECES as f64).then_some(k as usize)
}

/// The move as chords in the plane, and their largest sagitta (0 for a line); `None` when an
/// arc needs more than the cap.
fn chords(path: &Path, sagitta: f64) -> Option<(Vec<(Vec2, Vec2)>, f64)> {
    match *path {
        Path::Line { a, b } => Some((vec![(a.xy(), b.xy())], 0.0)),
        Path::Arc { r, sweep, .. } => {
            // A chord of angle θ ≤ π has the sagitta r·(1 − cos(θ/2)).
            let step = if sagitta < r {
                2.0 * m::acos(1.0 - sagitta / r)
            } else {
                m::PI / 2.0
            }
            .min(m::PI / 2.0);
            let n = (sweep.abs() / step).ceil().max(1.0);
            if n > MAX_PIECES as f64 {
                return None;
            }
            let n = n as usize;
            let theta = sweep.abs() / n as f64;
            let s = r * (1.0 - m::cos(theta / 2.0));
            let pts: Vec<Vec2> = (0..=n).map(|i| path.at(i as f64 / n as f64).xy()).collect();
            Some((pts.windows(2).map(|w| (w[0], w[1])).collect(), s))
        }
    }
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
