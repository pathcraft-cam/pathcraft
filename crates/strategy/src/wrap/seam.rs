//! Source: the cylinder as the plane taken modulo its circumference `P = 2π·r_w` (D174,
//! architecture §12.1, "The seam and curves that run all the way round"); a closed curve on a
//! cylinder either bounds a disc (winding 0) or runs once round its axis (winding ±1), the
//! topology of the annulus (M. P. do Carmo, "Differential Geometry of Curves and Surfaces",
//! 1976, §5-7 on covering spaces; the research repository, `algorithms/wrap-cylinder.md`,
//! "The seam, and regions all the way round"). The joining of pieces whose ends meet is the
//! import's endpoint chaining (`pathcraft_import::drawing`), with ends compared modulo `P`.
//!
//! The seam (M7.27): curves of a wrapped drawing whose ends coincide once one of them is moved
//! by a whole number of turns `±P` along `σ` are one curve on the cylinder. [`stitch`] joins
//! them, so that a region drawn split at the seam (as a developed sheet exports it: pieces that
//! end on its two edges `σ = ±P/2`) is one closed curve, and so one region. Only joins across a
//! turn are made: pieces that meet on the plane itself were joined by the import, so a drawing
//! that crosses no seam is returned as it is.
//!
//! Each curve is then told apart ([`Wound`]): a closed curve bounds a patch of the cylinder; an
//! open curve whose ends differ by exactly one turn (`±P` along `σ`, the same `x`) runs once
//! round the axis, a periodic curve, which has no inside; any other open curve is a path.
//!
//! Stitched curves take the place of their first piece in the drawing's order, so a wrapped
//! operation counts its curves and regions (`geometry.select`) on the stitched drawing.

use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

/// Ends that lie this close (mm) after a shift by a whole turn are one point: the import's own
/// chaining tolerance, so that a join across the seam is made exactly where one on the plane
/// would be.
pub const SEAM_TOL: f64 = pathcraft_import::CHAIN_TOL;

/// What a curve of a wrapped drawing is on the cylinder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wound {
    /// A closed curve: it bounds a patch of the cylinder (winding 0).
    Closed,
    /// An open curve whose ends differ by one turn: it runs once round the axis (winding ±1),
    /// `1` when `σ` grows along it, `-1` when it falls.
    Periodic(i8),
    /// Any other open curve.
    Open,
}

/// A wrapped drawing with its pieces joined across the seam.
#[derive(Debug, Clone, PartialEq)]
pub struct Stitched {
    pub curves: Vec<Polyline>,
    pub wound: Vec<Wound>,
    /// For each curve, the drawing's curves it was joined from, in the order they run.
    pub pieces: Vec<Vec<usize>>,
}

/// One open piece of a chain being built: a drawing curve, its direction and its shift in σ.
#[derive(Debug, Clone, Copy)]
struct Piece {
    curve: usize,
    reversed: bool,
    shift: f64,
}

/// The vertices of `c` run backwards: each bulge moves to the vertex before it, negated.
fn reversed(c: &Polyline) -> Vec<Vertex> {
    let vs = c.vertices();
    let n = vs.len();
    (0..n)
        .map(|k| {
            let i = n - 1 - k;
            let bulge = if k + 1 < n {
                vs.get(i - 1).map_or(0.0, |v| -v.bulge)
            } else {
                0.0
            };
            Vertex {
                p: vs.get(i).map_or(Vec2::ZERO, |v| v.p),
                bulge,
            }
        })
        .collect()
}

fn ends(vs: &[Vertex]) -> Option<(Vec2, Vec2)> {
    Some((vs.first()?.p, vs.last()?.p))
}

/// The number of whole turns `k` (±1) for which `b` lies within [`SEAM_TOL`] of `a + k·P`
/// along σ, at the same x.
fn turn_between(a: Vec2, b: Vec2, period: f64) -> Option<f64> {
    [1.0, -1.0].into_iter().find(|k| {
        let d = Vec2::new(b.x - a.x, b.y - (a.y + k * period));
        d.length() <= SEAM_TOL
    })
}

/// Joins the open curves of `curves` whose ends meet across a whole turn of `period` (the
/// circumference `P`), and tells every curve apart (module note). The joined vertex is the
/// earlier piece's end. The work is bounded: each join uses up one piece.
pub fn stitch(curves: &[Polyline], period: f64) -> Result<Stitched, String> {
    if !(period.is_finite() && period > 0.0) {
        return Err(format!("the circumference {period} mm is not a length"));
    }
    let n = curves.len();
    let mut used = vec![false; n];
    let mut out = Stitched {
        curves: Vec::with_capacity(n),
        wound: Vec::with_capacity(n),
        pieces: Vec::with_capacity(n),
    };
    for i in 0..n {
        let Some(c) = curves.get(i) else { continue };
        if used.get(i).copied().unwrap_or(true) {
            continue;
        }
        if let Some(u) = used.get_mut(i) {
            *u = true;
        }
        if c.is_closed() {
            out.curves.push(c.clone());
            out.wound.push(Wound::Closed);
            out.pieces.push(vec![i]);
            continue;
        }
        // A chain from this piece forward, then backward from its start.
        let mut chain = vec![Piece {
            curve: i,
            reversed: false,
            shift: 0.0,
        }];
        for forward in [true, false] {
            loop {
                // A chain whose ends meet, on the plane or a turn apart, is complete.
                if complete(curves, &chain, period) {
                    break;
                }
                let Some(&tip) = (if forward { chain.last() } else { chain.first() }) else {
                    break;
                };
                let Some(tip_curve) = curves.get(tip.curve) else {
                    break;
                };
                let vs = if tip.reversed {
                    reversed(tip_curve)
                } else {
                    tip_curve.vertices().to_vec()
                };
                let Some((s, e)) = ends(&vs) else { break };
                let at = if forward { e } else { s };
                let at = Vec2::new(at.x, at.y + tip.shift);
                // The first unused open curve, in the drawing's order, with an end one turn
                // from `at`.
                let next = (0..n).find_map(|j| {
                    if used.get(j).copied().unwrap_or(true) {
                        return None;
                    }
                    let cj = curves.get(j)?;
                    if cj.is_closed() {
                        return None;
                    }
                    let (sj, ej) = ends(cj.vertices())?;
                    // Forward: the next piece starts at `at`; backward: the one before ends there.
                    let (own, other) = if forward { (sj, ej) } else { (ej, sj) };
                    if let Some(k) = turn_between(at, own, period) {
                        return Some(Piece {
                            curve: j,
                            reversed: false,
                            shift: -k * period,
                        });
                    }
                    turn_between(at, other, period).map(|k| Piece {
                        curve: j,
                        reversed: true,
                        shift: -k * period,
                    })
                });
                let Some(p) = next else { break };
                if let Some(u) = used.get_mut(p.curve) {
                    *u = true;
                }
                if forward {
                    chain.push(p);
                } else {
                    chain.insert(0, p);
                }
            }
        }
        // The joined curve stands at its first piece's place: `i` is the lowest unused index,
        // so every piece joined to it comes later in the drawing.
        let (curve, wound) = join(curves, &chain, period)?;
        out.curves.push(curve);
        out.wound.push(wound);
        out.pieces.push(chain.iter().map(|p| p.curve).collect());
    }
    Ok(out)
}

/// Whether the chain's ends meet on the plane or one turn apart (once its pieces are shifted).
fn complete(curves: &[Polyline], chain: &[Piece], period: f64) -> bool {
    let end = |p: &Piece, last: bool| -> Option<Vec2> {
        let c = curves.get(p.curve)?;
        let (s, e) = ends(c.vertices())?;
        let q = if last != p.reversed { e } else { s };
        Some(Vec2::new(q.x, q.y + p.shift))
    };
    let (Some(a), Some(b)) = (
        chain.first().and_then(|p| end(p, false)),
        chain.last().and_then(|p| end(p, true)),
    ) else {
        return true;
    };
    (chain.len() > 1 && (b - a).length() <= SEAM_TOL) || turn_between(a, b, period).is_some()
}

/// The chain's pieces as one curve, closed where its ends meet on the plane (after the
/// shifts), and what it is.
fn join(curves: &[Polyline], chain: &[Piece], period: f64) -> Result<(Polyline, Wound), String> {
    let mut vs: Vec<Vertex> = Vec::new();
    for p in chain {
        let Some(c) = curves.get(p.curve) else {
            continue;
        };
        let mut piece = if p.reversed {
            reversed(c)
        } else {
            c.vertices().to_vec()
        };
        for v in &mut piece {
            v.p.y += p.shift;
        }
        match vs.last_mut() {
            // The joined vertex is the earlier piece's end, with the new piece's bulge.
            Some(last) => {
                if let Some(first) = piece.first() {
                    last.bulge = first.bulge;
                }
                vs.extend(piece.into_iter().skip(1));
            }
            None => vs = piece,
        }
    }
    let Some((s, e)) = ends(&vs) else {
        return Err("a joined curve has no vertices".to_owned());
    };
    if chain.len() > 1 && (e - s).length() <= SEAM_TOL {
        vs.pop();
        let closed = Polyline::new(vs, true).map_err(|err| format!("a joined curve: {err}"))?;
        return Ok((closed, Wound::Closed));
    }
    let wound = match turn_between(s, e, period) {
        Some(k) if k > 0.0 => Wound::Periodic(1),
        Some(_) => Wound::Periodic(-1),
        None => Wound::Open,
    };
    let open = Polyline::new(vs, false).map_err(|err| format!("a joined curve: {err}"))?;
    Ok((open, wound))
}
