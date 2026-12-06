//! The surface of a derived part with V-carvings (M5.37): each triangle of the stock's faces
//! split into convex cells with an affine height, the least of the flat cuts' height there and
//! every carving's surface (`carve`), for the mesh (`terrain`).
//!
//! Source: no published algorithm beyond its parts. A carving's surface lies
//! `start_depth + k·ρ` below the stock top inside its regions (`ρ` the distance to the
//! outline, `k = 1/tan(angle/2)`), no lower than its floor ([`Carve::floor`]), and
//! `start_depth − k·dist` below it outside them, no higher than the top (H. Blum's medial axis
//! transform, `carve`'s source note). A pocket that clears for a carving ([`Removal::Inset`])
//! lowers the cells where the carving's distance is at least its allowance to its bottom. The
//! least of several affine heights on a convex cell is found by splitting the cell where they
//! are equal (one half-plane clip each).

use crate::carve;
use crate::carve::Affine;
use crate::carve::Piece;
use crate::carve::Side;
use crate::carve::clip;
use crate::carve::is_sliver;
use crate::derive::Carve;
use crate::derive::Cut;
use crate::derive::Removal;
use crate::derive::Standing;
use crate::derive::even_odd;
use crate::terrain::Cell;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;

/// One carving, ready to evaluate.
struct Field<'a> {
    cut: &'a Cut,
    carve: &'a Carve,
    floor: f64,
    /// The plane the walls meet the outline in: the stock top less the start depth.
    start: f64,
    inside: Vec<Piece>,
    outside: Vec<Piece>,
    /// How far each side's pieces reach (mm of distance).
    reach_in: f64,
    reach_out: f64,
    /// The pockets clearing for it: (allowance, bottom).
    insets: Vec<(f64, f64)>,
    /// Every outline segment, for the distance at a point.
    segments: Vec<(Vec2, Vec2)>,
}

/// Every triangle of every face inside the stock as convex cells with their heights. `pts`,
/// `tris`, `height` and `samples` are the faces of `derive`: corners, triangles, flat height
/// (`None`: nothing left) and a point inside (`None`: outside the stock).
pub(crate) fn cells(
    stock: Aabb3,
    cuts: &[Cut],
    standing: &[Standing],
    pts: &[Vec2],
    tris: &[Vec<[u32; 3]>],
    height: &[Option<f64>],
    samples: &[Option<Vec2>],
) -> Result<Vec<Cell>, String> {
    let (zb, zt) = (stock.min.z, stock.max.z);
    let mut fields: Vec<Field> = Vec::new();
    for c in cuts {
        let Removal::Carve(k) = &c.removal else {
            continue;
        };
        if !(k.depth_per_mm.is_finite() && k.depth_per_mm > 0.0) {
            return Err(format!(
                "a V-carving has no usable angle (depth per mm {})",
                k.depth_per_mm
            ));
        }
        if !(k.start_depth.is_finite() && k.start_depth >= 0.0) {
            return Err(format!(
                "a V-carving's start depth must be at least 0 ({})",
                k.start_depth
            ));
        }
        let floor = k.floor(zt)?;
        // A floor below the stock's bottom is reached only where a wall crosses the bottom,
        // which the mesh refuses (`terrain`).
        let start = zt - k.start_depth;
        let rings = carve::oriented(&k.rings);
        let segments = rings
            .iter()
            .flat_map(|r| {
                let n = r.len();
                (0..n).filter_map(move |i| Some((*r.get(i)?, *r.get((i + 1) % n)?)))
            })
            .collect();
        fields.push(Field {
            cut: c,
            carve: k,
            floor,
            start,
            inside: Vec::new(),
            outside: Vec::new(),
            reach_in: (start - floor) / k.depth_per_mm,
            reach_out: k.start_depth / k.depth_per_mm,
            insets: Vec::new(),
            segments,
        });
    }
    for c in cuts {
        let Removal::Inset { rings, allowance } = &c.removal else {
            continue;
        };
        if !(allowance.is_finite() && *allowance > 0.0) {
            return Err(format!(
                "a pocket's allowance must be above 0 ({allowance})"
            ));
        }
        let Some(f) = fields.iter_mut().find(|f| f.carve.rings == *rings) else {
            return Err(
                "a pocket clears for a V-carving on its curves, and there is none".to_owned(),
            );
        };
        f.insets.push((*allowance, c.bottom));
    }
    for f in &mut fields {
        let rings = carve::oriented(&f.carve.rings);
        let reach = f.insets.iter().fold(f.reach_in, |r, &(a, _)| r.max(a));
        f.reach_in = reach;
        f.inside = carve::pieces(&rings, Side::Inside, reach, f.carve.depth_per_mm)?;
        f.outside = carve::pieces(&rings, Side::Outside, f.reach_out, f.carve.depth_per_mm)?;
    }

    let corner = |i: u32| pts.get(i as usize).copied().unwrap_or_default();
    let mut out = Vec::new();
    for ((t, h), sample) in tris.iter().zip(height).zip(samples) {
        let Some(sample) = *sample else { continue };
        let flat = h.unwrap_or(zb);
        for tri in t {
            let mut poly: Vec<Vec2> = tri.iter().map(|&i| corner(i)).collect();
            if carve::area(&poly) < 0.0 {
                poly.reverse();
            }
            if is_sliver(&poly) {
                continue;
            }
            let mut cur = vec![Cell {
                poly: poly.clone(),
                z: Affine::constant(flat),
            }];
            for f in &fields {
                if f.cut.stopped(sample, standing) {
                    continue;
                }
                let inside = even_odd(&f.carve.rings, sample);
                if !inside && f.carve.start_depth <= 0.0 {
                    continue;
                }
                let carved = carve_cells(f, &poly, inside, zt);
                cur = overlay_min(&cur, &carved);
            }
            if out.len() + cur.len() > crate::terrain::MAX_CELLS {
                return Err(format!(
                    "the derived part needs more than {} faces",
                    crate::terrain::MAX_CELLS
                ));
            }
            out.extend(cur);
        }
    }
    Ok(out)
}

/// The carving's surface over the convex polygon `poly`, inside or outside its regions.
fn carve_cells(f: &Field, poly: &[Vec2], inside: bool, top: f64) -> Vec<Cell> {
    let k = f.carve.depth_per_mm;
    let (lo, hi) = bounds(poly);
    let rad = (hi - lo).length() / 2.0;
    let centre = (lo + hi) * 0.5;
    let rho = f
        .segments
        .iter()
        .map(|&(a, b)| carve::point_segment_distance(centre, a, b))
        .fold(f64::INFINITY, f64::min);
    let (pieces, reach) = if inside {
        (&f.inside, f.reach_in)
    } else {
        (&f.outside, f.reach_out)
    };
    // A piece is the least somewhere in the polygon only within the distance there.
    let cap = reach.min(rho + 2.0 * rad) + 1e-9;
    let near = pieces
        .iter()
        .filter(|p| carve::segment_box_distance(p.near.0, p.near.1, lo, hi) <= cap);
    let field = carve::envelope(poly, near);
    let mut cells = Vec::new();
    for (c, d) in field {
        if inside {
            // Below the start plane by k·d, no lower than the floor; `None`: beyond the reach,
            // on the floor.
            let rf = (f.start - f.floor) / k;
            let parts: Vec<(Vec<Vec2>, Affine)> = match d {
                None => vec![(c, Affine::constant(f.floor))],
                Some(d) => split(&c, &d.scaled(1.0, -rf))
                    .into_iter()
                    .map(|(p, beyond)| {
                        let z = if beyond {
                            Affine::constant(f.floor)
                        } else {
                            d.scaled(-k, f.start)
                        };
                        (p, z)
                    })
                    .collect(),
            };
            for (p, z) in parts {
                let mut here = vec![Cell { poly: p, z }];
                for &(a, b) in &f.insets {
                    let mut next = Vec::new();
                    for cell in here {
                        match d {
                            // Beyond every piece's reach, which is at least the allowance.
                            None => next.extend(min_with(&cell, &Affine::constant(b))),
                            Some(d) => {
                                for (q, cleared) in split(&cell.poly, &d.scaled(1.0, -a)) {
                                    let part = Cell { poly: q, z: cell.z };
                                    if cleared {
                                        next.extend(min_with(&part, &Affine::constant(b)));
                                    } else {
                                        next.push(part);
                                    }
                                }
                            }
                        }
                    }
                    here = next;
                }
                cells.extend(here);
            }
        } else {
            // Above the start plane by k·e, no higher than the top.
            let re = f.reach_out;
            match d {
                None => cells.push(Cell {
                    poly: c,
                    z: Affine::constant(top),
                }),
                Some(e) => {
                    for (p, beyond) in split(&c, &e.scaled(1.0, -re)) {
                        let z = if beyond {
                            Affine::constant(top)
                        } else {
                            e.scaled(k, f.start)
                        };
                        cells.push(Cell { poly: p, z });
                    }
                }
            }
        }
    }
    cells
}

fn bounds(poly: &[Vec2]) -> (Vec2, Vec2) {
    let first = poly.first().copied().unwrap_or_default();
    poly.iter()
        .fold((first, first), |(lo, hi), &p| (lo.min(p), hi.max(p)))
}

/// The polygon split where `h ≥ 0` (true) and `h < 0` (false), slivers dropped.
fn split(poly: &[Vec2], h: &Affine) -> Vec<(Vec<Vec2>, bool)> {
    let mut out = Vec::with_capacity(2);
    if poly.iter().all(|&p| h.at(p) >= 0.0) {
        out.push((poly.to_vec(), true));
        return out;
    }
    if poly.iter().all(|&p| h.at(p) <= 0.0) {
        out.push((poly.to_vec(), false));
        return out;
    }
    for (side, plane) in [(true, *h), (false, h.scaled(-1.0, 0.0))] {
        let q = clip(poly, &plane);
        if !is_sliver(&q) {
            out.push((q, side));
        }
    }
    out
}

/// The cell with the least of its height and `g`.
fn min_with(cell: &Cell, g: &Affine) -> Vec<Cell> {
    split(&cell.poly, &g.minus(&cell.z))
        .into_iter()
        .map(|(poly, keep)| Cell {
            poly,
            z: if keep { cell.z } else { *g },
        })
        .collect()
}

/// The least of two partitions of one convex polygon.
fn overlay_min(a: &[Cell], b: &[Cell]) -> Vec<Cell> {
    let mut out = Vec::new();
    for x in a {
        let (xl, xh) = bounds(&x.poly);
        for y in b {
            let (yl, yh) = bounds(&y.poly);
            if xh.x < yl.x || yh.x < xl.x || xh.y < yl.y || yh.y < xl.y {
                continue;
            }
            let mut k = x.poly.clone();
            let n = y.poly.len();
            for i in 0..n {
                let (Some(&q0), Some(&q1)) = (y.poly.get(i), y.poly.get((i + 1) % n)) else {
                    continue;
                };
                k = clip(&k, &Affine::along((q1 - q0).perp(), q0));
                if k.len() < 3 {
                    break;
                }
            }
            if k.len() < 3 || is_sliver(&k) {
                continue;
            }
            out.extend(min_with(&Cell { poly: k, z: x.z }, &y.z));
        }
    }
    out
}
