//! The 2D geometry an operation selects: curves, regions and circles of its drawing.
//!
//! Source: no published algorithm. Selection follows the job format (architecture §3): curve
//! indices count every curve of the file in the order it starts there; region indices count the
//! even-odd regions of the closed curves (`geom::regions_from_loops`) in the order of their outer
//! curves. A full circle is a closed curve of arcs on one centre and radius.

use crate::Context;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Selection;

/// Arcs whose centres and radii agree this closely (mm) belong to one circle.
const CIRCLE_TOL: f64 = 1e-6;

/// What reads an operation's drawing: a cutter's [`Context`], or a laser's
/// (`laser::LaserContext`).
pub trait Drawing {
    /// The curves of the drawing in the workpiece frame's XY plane, `None` without one.
    fn planar(&self) -> Option<&[Polyline]>;
    /// JSON pointer of the operation.
    fn op_pointer(&self) -> &str;
}

impl Drawing for Context {
    fn planar(&self) -> Option<&[Polyline]> {
        self.planar.as_deref()
    }
    fn op_pointer(&self) -> &str {
        &self.op_pointer
    }
}

/// The curves of the operation's drawing; an error when the operation has none.
pub fn curves<D: Drawing + ?Sized>(ctx: &D) -> Result<&[Polyline], StrategyError> {
    ctx.planar().ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{}/geometry/part", ctx.op_pointer()),
            "this operation reads the curves of a 2D drawing (DXF or SVG)",
        )
    })
}

/// The selected curves with their indices.
pub fn selected_curves<'a, D: Drawing + ?Sized>(
    ctx: &'a D,
    select: &Selection,
) -> Result<Vec<(usize, &'a Polyline)>, StrategyError> {
    let all = curves(ctx)?;
    let at = format!("{}/geometry/select", ctx.op_pointer());
    match select {
        Selection::All => Ok(all.iter().enumerate().collect()),
        Selection::Curves(ids) => ids
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let i = i as usize;
                all.get(i).map(|c| (i, c)).ok_or_else(|| {
                    StrategyError::new(
                        code::INVALID_VALUE,
                        format!("{at}/curves/{k}"),
                        format!(
                            "the drawing has {} curves (0 to {})",
                            all.len(),
                            all.len().saturating_sub(1)
                        ),
                    )
                })
            })
            .collect(),
        Selection::Regions(_) => {
            // The curves bounding the selected regions.
            let regions = selected_regions(ctx, select)?;
            let mut out = Vec::new();
            for r in &regions {
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    if let Some((i, c)) = all.iter().enumerate().find(|(_, c)| same_curve(c, b)) {
                        out.push((i, c));
                    }
                }
            }
            out.sort_by_key(|o| o.0);
            out.dedup_by_key(|o| o.0);
            Ok(out)
        }
        Selection::Faces(_) | Selection::Edges(_) => Err(StrategyError::new(
            code::UNSUPPORTED,
            at,
            "faces and edges select 3D parts",
        )),
    }
}

/// Whether two closed curves are the same up to direction.
fn same_curve(a: &Polyline, b: &Polyline) -> bool {
    a == b || *a == b.reversed()
}

/// The selected regions: the even-odd regions of all closed curves (`all`), of the selected
/// closed curves (`curves`), or the ones picked by index (`regions`).
pub fn selected_regions<D: Drawing + ?Sized>(
    ctx: &D,
    select: &Selection,
) -> Result<Vec<Region>, StrategyError> {
    let all = curves(ctx)?;
    let at = format!("{}/geometry/select", ctx.op_pointer());
    let closed_of =
        |list: Vec<(usize, &Polyline)>| -> Result<(Vec<usize>, Vec<Polyline>), StrategyError> {
            let mut idx = Vec::new();
            let mut loops = Vec::new();
            for (i, c) in list {
                if c.is_closed() {
                    idx.push(i);
                    loops.push(c.clone());
                }
            }
            Ok((idx, loops))
        };
    let build = |idx: &[usize], loops: &[Polyline]| -> Result<Vec<Region>, StrategyError> {
        regions_from_loops(loops).map_err(|e| {
            StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/geometry", ctx.op_pointer()),
                loops_error(e, idx),
            )
        })
    };
    match select {
        Selection::All => {
            let (idx, loops) = closed_of(all.iter().enumerate().collect())?;
            build(&idx, &loops)
        }
        Selection::Curves(_) => {
            let chosen = selected_curves(ctx, select)?;
            if let Some((k, (i, _))) = chosen.iter().enumerate().find(|(_, (_, c))| !c.is_closed())
            {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{at}/curves/{k}"),
                    format!("curve {i} is open; regions need closed curves"),
                ));
            }
            let (idx, loops) = closed_of(chosen)?;
            build(&idx, &loops)
        }
        Selection::Regions(ids) => {
            let (idx, loops) = closed_of(all.iter().enumerate().collect())?;
            let regions = build(&idx, &loops)?;
            ids.iter()
                .enumerate()
                .map(|(k, &i)| {
                    regions.get(i as usize).cloned().ok_or_else(|| {
                        StrategyError::new(
                            code::INVALID_VALUE,
                            format!("{at}/regions/{k}"),
                            format!("the drawing has {} regions", regions.len()),
                        )
                    })
                })
                .collect()
        }
        Selection::Faces(_) | Selection::Edges(_) => Err(StrategyError::new(
            code::UNSUPPORTED,
            at,
            "faces and edges select 3D parts",
        )),
    }
}

/// What is wrong with closed curves that `geom::regions_from_loops` refused, naming the curves
/// by their indices in the drawing (`idx[k]` is the index of loop `k`).
pub(crate) fn loops_error(e: GeomError, idx: &[usize]) -> String {
    let name = |k: usize| idx.get(k).copied().unwrap_or(k);
    match e {
        GeomError::Crossing { first, second, at } if first == second => {
            format!("curve {} crosses itself at {at}", name(first))
        }
        GeomError::Crossing { first, second, at } => {
            format!(
                "curves {} and {} cross or touch at {at}",
                name(first),
                name(second)
            )
        }
        GeomError::Degenerate { curve } => {
            format!("curve {} encloses no area", name(curve))
        }
        other => other.to_string(),
    }
}

/// Centre and diameter when `c` is a full circle: closed, every segment an arc on one centre
/// and radius, sweeping one full turn in one direction.
pub fn circle(c: &Polyline) -> Option<(Vec2, f64)> {
    if !c.is_closed() {
        return None;
    }
    let mut first: Option<(Vec2, f64)> = None;
    let mut sweep = 0.0;
    for s in c.segments() {
        let g = s.arc()?;
        match first {
            None => first = Some((g.center, g.radius)),
            Some((c0, r0)) => {
                if (g.center - c0).length() > CIRCLE_TOL || (g.radius - r0).abs() > CIRCLE_TOL {
                    return None;
                }
            }
        }
        sweep += g.sweep;
    }
    let (center, r) = first?;
    ((sweep.abs() - 2.0 * m::PI).abs() <= 1e-9).then_some((center, 2.0 * r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Vertex;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn circles_are_recognised() {
        let full = Polyline::new(
            vec![Vertex::arc(v(3.0, 0.0), 1.0), Vertex::arc(v(1.0, 0.0), 1.0)],
            true,
        )
        .unwrap();
        assert_eq!(circle(&full), Some((v(2.0, 0.0), 2.0)));
        assert_eq!(circle(&full.reversed()).map(|c| c.1), Some(2.0));
        // Four quarter arcs make a circle too.
        let q = m::tan(m::PI / 8.0);
        let quarters = Polyline::new(
            vec![
                Vertex::arc(v(1.0, 0.0), q),
                Vertex::arc(v(0.0, 1.0), q),
                Vertex::arc(v(-1.0, 0.0), q),
                Vertex::arc(v(0.0, -1.0), q),
            ],
            true,
        )
        .unwrap();
        assert!(
            circle(&quarters).is_some_and(|(c, d)| c.length() < 1e-12 && (d - 2.0).abs() < 1e-12)
        );
        // A slot (arcs and lines) is not a circle; neither is an open half circle.
        let slot = Polyline::new(
            vec![
                Vertex::line(v(0.0, -1.0)),
                Vertex::arc(v(4.0, -1.0), 1.0),
                Vertex::line(v(4.0, 1.0)),
                Vertex::arc(v(0.0, 1.0), 1.0),
            ],
            true,
        )
        .unwrap();
        assert_eq!(circle(&slot), None);
        let half = Polyline::new(
            vec![Vertex::arc(v(1.0, 0.0), 1.0), Vertex::line(v(-1.0, 0.0))],
            false,
        )
        .unwrap();
        assert_eq!(circle(&half), None);
    }
}
