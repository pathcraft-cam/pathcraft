//! Unreachable material: what a round tool cannot reach, located and measured.
//!
//! Source: mathematical morphology (J. Serra, "Image Analysis and Mathematical Morphology",
//! Academic Press 1982, ch. II, opening and closing). A round tool of radius r moving inside a
//! region T reaches exactly its opening, (T ⊖ r) ⊕ r, computed here with two offsets; working
//! outside T it leaves the closing, (T ⊕ r) ⊖ r. The difference between the larger and the
//! smaller set is the material left behind (or left over) in corners and necks. Its pieces lie
//! where the two boundaries part; each is found from boundary samples and measured by sampling
//! a grid around it.

use crate::Diagnostic;
use crate::Severity;
use crate::code;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;

/// Pieces smaller than this (mm²) are not reported (roadmap M1 exit criterion).
pub const MIN_AREA: f64 = 0.1;
/// Boundary points farther than this (mm) from the other set's boundary mark a piece.
const APART: f64 = 1e-3;
/// Grid cell size (mm) when measuring a piece, and the most samples per side.
const CELL: f64 = 0.05;
const MAX_GRID: usize = 512;
/// At most this many pieces are reported one by one; the rest are counted.
const MAX_REPORTED: usize = 20;
/// Boundary points searched between two checks of the cancellation token.
const CHECK_POINTS: usize = 16;

/// The opening of `target` by a disc of radius `r`: what a tool of radius r inside it reaches.
pub fn opening(target: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for t in target {
        for z in t.offset(-r, OffsetLimits::default())? {
            out.extend(z.offset(r, OffsetLimits::default())?);
        }
    }
    Ok(out)
}

/// The closing of `target` by a disc of radius `r`: what stays when a tool of radius r works
/// around it from outside.
pub fn closing(target: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for t in target {
        for g in t.offset(r, OffsetLimits::default())? {
            out.extend(g.offset(-r, OffsetLimits::default())?);
        }
    }
    Ok(out)
}

fn contains(set: &[Region], p: Vec2) -> bool {
    set.iter().any(|r| r.contains(p))
}

/// Boundary points of `set`: vertices and segment midpoints of a fine linearisation.
fn boundary_points(set: &[Region]) -> Vec<Vec<Vec2>> {
    set.iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .filter_map(|b| {
            let pts = b.linearize(1e-3, 200_000).ok()?;
            let n = pts.len();
            let mut out = Vec::with_capacity(2 * n);
            for i in 0..n {
                let (Some(&a), Some(&c)) = (pts.get(i), pts.get((i + 1) % n)) else {
                    continue;
                };
                out.push(a);
                out.push((a + c) * 0.5);
            }
            Some(out)
        })
        .collect()
}

/// Whether `p` lies within `APART` of the boundary through the points `rings` (each a closed
/// ring of vertices and midpoints, in order).
fn near_any(rings: &[Vec<Vec2>], p: Vec2) -> bool {
    rings.iter().any(|ring| {
        let n = ring.len();
        (0..n).any(|i| {
            let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                return false;
            };
            let d = b - a;
            let dd = d.dot(d);
            let t = if dd > 0.0 {
                ((p - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (a + d * t)).length() <= APART
        })
    })
}

/// The pieces of `larger` minus `smaller` (with `smaller` ⊆ `larger`): for each, a point inside
/// it and its area. `reach` widens the measuring box around a piece's boundary samples. The
/// search takes seconds on a large level of Z-level roughing, so it checks `cancel` as it goes
/// (M2e.9).
pub fn pieces(
    larger: &[Region],
    smaller: &[Region],
    reach: f64,
    cancel: &Cancel,
) -> Result<Vec<(Vec2, f64)>, Cancelled> {
    let large_b = boundary_points(larger);
    let small_b = boundary_points(smaller);
    // Runs of consecutive boundary points of `larger` that are off `smaller`'s boundary.
    let mut clusters: Vec<Vec<Vec2>> = Vec::new();
    for ring in &large_b {
        let mut off: Vec<bool> = Vec::with_capacity(ring.len());
        for chunk in ring.chunks(CHECK_POINTS) {
            cancel.check()?;
            off.extend(chunk.iter().map(|p| !near_any(&small_b, *p)));
        }
        if !off.iter().any(|&o| o) {
            continue;
        }
        // Start after an "on" point so a run that wraps the start is not split.
        let n = ring.len();
        let start = off.iter().position(|&o| !o).unwrap_or(0);
        let mut run: Vec<Vec2> = Vec::new();
        for k in 1..=n {
            let i = (start + k) % n;
            match (off.get(i), ring.get(i)) {
                (Some(true), Some(&p)) => run.push(p),
                _ => {
                    if !run.is_empty() {
                        clusters.push(std::mem::take(&mut run));
                    }
                }
            }
        }
        if !run.is_empty() {
            clusters.push(run);
        }
    }
    let mut out = Vec::new();
    for c in clusters {
        let Some(mut bb) = Aabb2::from_points(c.iter().copied()) else {
            continue;
        };
        bb.min = bb.min - Vec2::new(reach, reach);
        bb.max = bb.max + Vec2::new(reach, reach);
        let size = bb.size();
        let (nx, ny) = (
            ((size.x / CELL).ceil() as usize).clamp(16, MAX_GRID),
            ((size.y / CELL).ceil() as usize).clamp(16, MAX_GRID),
        );
        let cell = Vec2::new(size.x / nx as f64, size.y / ny as f64);
        let mut hits = 0usize;
        let mut sum = Vec2::ZERO;
        for i in 0..nx {
            cancel.check()?;
            for j in 0..ny {
                let p = bb.min + Vec2::new(cell.x * (i as f64 + 0.5), cell.y * (j as f64 + 0.5));
                if contains(larger, p) && !contains(smaller, p) {
                    hits += 1;
                    sum = sum + p;
                }
            }
        }
        if hits > 0 {
            out.push((sum * (1.0 / hits as f64), hits as f64 * cell.x * cell.y));
        }
    }
    Ok(out)
}

/// Warnings for the pieces larger than [`MIN_AREA`]: what the tool leaves in corners and necks.
pub fn report(pieces: &[(Vec2, f64)], pointer: &str, what: &str) -> Vec<Diagnostic> {
    let big: Vec<&(Vec2, f64)> = pieces.iter().filter(|p| p.1 > MIN_AREA).collect();
    let mut out: Vec<Diagnostic> = big
        .iter()
        .take(MAX_REPORTED)
        .map(|(p, a)| Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: pointer.to_owned(),
            message: format!("about {a:.2} mm² {what} near {p}"),
        })
        .collect();
    if big.len() > MAX_REPORTED {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: pointer.to_owned(),
            message: format!("{} more such places", big.len() - MAX_REPORTED),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vertex;
    use pathcraft_geom::m;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn region(pts: &[(f64, f64)]) -> Region {
        Region::new(
            Polyline::new(
                pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
                true,
            )
            .unwrap(),
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn square_corners_are_found_and_measured() {
        let sq = [region(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ])];
        let r = 3.0;
        let open = opening(&sq, r).unwrap();
        let p = pieces(&sq, &open, r, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 4, "{p:?}");
        // Each corner leaves r²(1 − π/4); the 0.05 mm sampling grid measures it within 5 %.
        let corner = r * r * (1.0 - m::PI / 4.0);
        for (c, a) in &p {
            assert!((a - corner).abs() < 0.05 * corner, "{a} vs {corner}");
            let to_corner = [v(0.0, 0.0), v(40.0, 0.0), v(40.0, 20.0), v(0.0, 20.0)]
                .iter()
                .map(|k| (*k - *c).length())
                .fold(f64::INFINITY, f64::min);
            assert!(to_corner < r, "{c}");
        }
        let d = report(&p, "/x", "left uncut");
        assert_eq!(d.len(), 4);
        assert!(d[0].message.contains("left uncut near"));
        // A small tool's corners are below the reporting threshold: r = 0.5 leaves 0.054 mm².
        let p = pieces(&sq, &opening(&sq, 0.5).unwrap(), 0.5, &Cancel::never()).unwrap();
        assert!(report(&p, "/x", "left uncut").is_empty());
    }

    #[test]
    fn inside_corners_stay_when_cutting_around() {
        // An L-shaped part: its one inside corner keeps material when cut from outside.
        let l = [region(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (10.0, 10.0),
            (10.0, 30.0),
            (0.0, 30.0),
        ])];
        let r = 3.0;
        let close = closing(&l, r).unwrap();
        let p = pieces(&close, &l, r, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert!((p[0].0 - v(10.0, 10.0)).length() < r);
        let corner = r * r * (1.0 - m::PI / 4.0);
        assert!(
            (p[0].1 - corner).abs() < 0.05 * corner,
            "{} vs {corner}",
            p[0].1
        );
        // A convex part has none.
        let sq = [region(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ])];
        assert!(
            pieces(&closing(&sq, r).unwrap(), &sq, r, &Cancel::never())
                .unwrap()
                .is_empty()
        );
    }
}
