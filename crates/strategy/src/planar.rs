//! The 2D geometry an operation selects: curves, regions and circles of its drawing.
//!
//! Source: no published algorithm. Selection follows the job format (architecture §3): curve
//! indices count every curve of the file in the order it starts there; region indices count the
//! even-odd regions of the closed curves (`geom::regions_from_loops`) in the order of their outer
//! curves. A full circle is a closed curve of arcs on one centre and radius.

use crate::Context;
use crate::ErrorDetail;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::loop_crossings;
use pathcraft_geom::m;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Selection;

/// Arcs whose centres and radii agree this closely (mm) belong to one circle.
pub const CIRCLE_TOL: f64 = 1e-6;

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
                            "the drawing has {} curves, indices 0 to {}",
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
            let mut err = loops_failure(e, idx, loops, format!("{}/geometry", ctx.op_pointer()));
            if err.code == code::CROSSING_CURVES {
                let (what, fix) = match select {
                    Selection::Regions(ids) => (
                        "the operation selects regions, which every closed curve of the drawing \
                         bounds",
                        outer_curves(idx, loops, ids),
                    ),
                    Selection::Curves(_) => ("the operation selects them", None),
                    _ => ("the operation selects the whole drawing", None),
                };
                err.message = format!("{}; {what}", err.message);
                err.details.extend(fix);
            }
            err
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
                    format!(
                        "contour {} is open; regions need closed curves",
                        crate::contour_number(*i)
                    ),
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

/// The most places where curves cross that an error lists; the rest are counted.
pub const LISTED_CROSSINGS: usize = 20;

/// The error for closed curves that `geom::regions_from_loops` refused with `e`, naming the
/// curves by their indices in the drawing (`idx[k]` is the index of loop `k`). Curves that
/// cross or touch are `crossing_curves`, with every place as a detail (the first
/// [`LISTED_CROSSINGS`], and the count of all in the message); anything else is
/// `invalid_value`.
pub(crate) fn loops_failure(
    e: GeomError,
    idx: &[usize],
    loops: &[Polyline],
    pointer: impl Into<String>,
) -> StrategyError {
    let name = |k: usize| idx.get(k).copied().unwrap_or(k);
    let place = |first: usize, second: usize, at: Vec2| -> ErrorDetail {
        let (message, curves) = if first == second {
            (
                format!(
                    "contour {} crosses itself at {at}",
                    crate::contour_number(name(first))
                ),
                vec![name(first)],
            )
        } else {
            (
                format!(
                    "contours {} and {} cross or touch at {at}",
                    crate::contour_number(name(first)),
                    crate::contour_number(name(second))
                ),
                vec![name(first), name(second)],
            )
        };
        ErrorDetail {
            code: code::CROSSING_CURVES,
            message,
            curves,
            at: Some(at),
        }
    };
    match e {
        GeomError::Crossing { first, second, at } => {
            // Every place, so that the drawing can be put right in one go. Should the full
            // search fail or find none (it reads the same segments), the place refused stands.
            let all = loop_crossings(loops, LISTED_CROSSINGS).unwrap_or_default();
            let mut details: Vec<ErrorDetail> = all
                .list
                .iter()
                .map(|c| place(c.first, c.second, c.at))
                .collect();
            if details.is_empty() {
                details.push(place(first, second, at));
            }
            let total = all.total.max(details.len());
            let mut message = details
                .first()
                .map(|d| d.message.clone())
                .unwrap_or_default();
            if total > 1 {
                message = format!(
                    "{message}, the first of {}{total} places where closed curves of the \
                     drawing cross or touch",
                    if all.more { "more than " } else { "" }
                );
            }
            let mut err = StrategyError::new(code::CROSSING_CURVES, pointer, message);
            err.details = details;
            err
        }
        GeomError::Degenerate { curve } => StrategyError::new(
            code::INVALID_VALUE,
            pointer,
            format!(
                "contour {} encloses no area",
                crate::contour_number(name(curve))
            ),
        ),
        other => StrategyError::new(code::INVALID_VALUE, pointer, other.to_string()),
    }
}

/// For closed curves `loops` that cross (`idx[k]` is the drawing's index of loop `k`) and a
/// selection of the regions `ids`: the outer curves of those regions, as a detail that says
/// what selecting them instead does, when the regions' numbering does not depend on the curves
/// that cross. That holds when every crossing curve lies at the depth of a hole among the
/// curves that keep clear (a curve that touches no other is wholly inside or outside it), none
/// crosses itself, and no clear curve lies inside two crossing ones: then the regions' outer
/// curves are the clear curves inside an even number of others, in the drawing's order.
/// `None` otherwise, and for an index past the regions.
fn outer_curves(idx: &[usize], loops: &[Polyline], ids: &[u32]) -> Option<ErrorDetail> {
    let all = loop_crossings(loops, pathcraft_geom::MAX_CROSSINGS).ok()?;
    if all.more || all.total > all.list.len() {
        return None;
    }
    let mut crossing = vec![false; loops.len()];
    for c in &all.list {
        if c.first == c.second {
            return None;
        }
        for k in [c.first, c.second] {
            *crossing.get_mut(k)? = true;
        }
    }
    let crosses = |k: usize| crossing.get(k).copied().unwrap_or(false);
    // A point of each curve: on a curve that touches no other, any point tells its side.
    let probes: Vec<Option<Vec2>> = loops
        .iter()
        .map(|l| l.vertices().first().map(|v| v.p))
        .collect();
    let inside = |k: usize, of: usize| -> Option<bool> {
        let p = probes.get(k).copied().flatten()?;
        Some(k != of && loops.get(of)?.contains(p))
    };
    let mut outers = Vec::new();
    for k in 0..loops.len() {
        let mut clear = 0usize;
        let mut crossed = 0usize;
        for of in 0..loops.len() {
            if crosses(k) && crosses(of) {
                // Two curves that cross have no side of one another; two crossing curves that
                // keep apart must not nest, or the depth of the inner one is open.
                let pair = all
                    .list
                    .iter()
                    .any(|c| (c.first, c.second) == (k.min(of), k.max(of)) && c.first != c.second);
                if !pair && inside(k, of)? {
                    return None;
                }
                continue;
            }
            if inside(k, of)? {
                if crosses(of) {
                    crossed += 1;
                } else {
                    clear += 1;
                }
            }
        }
        if crosses(k) {
            if clear.is_multiple_of(2) {
                return None;
            }
        } else if crossed > 1 {
            return None;
        } else if (clear + crossed).is_multiple_of(2) {
            outers.push(k);
        }
    }
    let mut curves = Vec::new();
    let mut left_out = 0usize;
    for &i in ids {
        let k = *outers.get(i as usize)?;
        curves.push(*idx.get(k)?);
        left_out += (0..loops.len())
            .filter(|&other| inside(other, k).unwrap_or(false))
            .count();
    }
    if curves.is_empty() {
        return None;
    }
    let list = |v: &[String]| v.join(", ");
    // Both as a message numbers them, from 1.
    let curve_names: Vec<String> = (curves.iter())
        .map(|&c| crate::contour_number(c).to_string())
        .collect();
    let region_names: Vec<String> = (ids.iter())
        .map(|&r| u64::from(r).saturating_add(1).to_string())
        .collect();
    Some(ErrorDetail {
        code: code::SELECT_OUTER_CURVES,
        message: format!(
            "selecting contours {} in place of regions {} avoids the crossings: the operation \
             then reads those outer curves alone and leaves out the {left_out} curves inside \
             them",
            list(&curve_names),
            list(&region_names)
        ),
        curves,
        at: None,
    })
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

    struct Sheet(Vec<Polyline>);

    impl Drawing for Sheet {
        fn planar(&self) -> Option<&[Polyline]> {
            Some(&self.0)
        }
        fn op_pointer(&self) -> &str {
            "/setups/0/operations/0"
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
        let at = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        Polyline::new(
            at.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
            true,
        )
        .unwrap()
    }

    /// The reproducer of issue 467: a plate, an open line, and two shapes in it that overlap.
    fn overlapping() -> Sheet {
        Sheet(vec![
            rect(2.0, 2.0, 98.0, 48.0),
            Polyline::new(
                vec![Vertex::line(v(5.0, 5.0)), Vertex::line(v(9.0, 5.0))],
                false,
            )
            .unwrap(),
            rect(20.0, 15.0, 45.0, 35.0),
            rect(40.0, 20.0, 70.0, 30.0),
        ])
    }

    #[test]
    fn crossing_curves_are_listed_with_their_curves_and_places() {
        let d = overlapping();
        let e = selected_regions(&d, &Selection::Regions(vec![0])).unwrap_err();
        assert_eq!(e.code, code::CROSSING_CURVES);
        assert_eq!(e.pointer, "/setups/0/operations/0/geometry");
        assert!(
            e.message
                .starts_with("contours 3 and 4 cross or touch at (45, 20), the first of 2 places")
                && e.message.ends_with(
                    "the operation selects regions, which every closed curve of the drawing bounds"
                ),
            "{}",
            e.message
        );
        // Both places, with the drawing's indices of the curves (the open curve counts).
        let places: Vec<_> = e
            .details
            .iter()
            .filter(|x| x.code == code::CROSSING_CURVES)
            .map(|x| (x.curves.clone(), x.at))
            .collect();
        assert_eq!(
            places,
            [
                (vec![2, 3], Some(v(45.0, 20.0))),
                (vec![2, 3], Some(v(45.0, 30.0)))
            ]
        );
        // The plate's region does not depend on them: its outer curve is offered instead.
        let fix = e.details.last().unwrap();
        assert_eq!(fix.code, code::SELECT_OUTER_CURVES);
        assert_eq!((fix.curves.clone(), fix.at), (vec![0], None));
        assert!(
            fix.message.contains("leaves out the 2 curves inside"),
            "{}",
            fix.message
        );
        assert!(selected_regions(&d, &Selection::Curves(vec![0])).is_ok());
        // The whole drawing and the crossing curves themselves have nothing to offer.
        for select in [Selection::All, Selection::Curves(vec![2, 3])] {
            let e = selected_regions(&d, &select).unwrap_err();
            assert_eq!(e.code, code::CROSSING_CURVES);
            assert!(e.details.iter().all(|x| x.code == code::CROSSING_CURVES));
        }
        // The curves a region selection follows fail the same way.
        let e = selected_curves(&d, &Selection::Regions(vec![0])).unwrap_err();
        assert_eq!(e.code, code::CROSSING_CURVES);
    }

    #[test]
    fn outer_curves_are_offered_only_where_the_numbering_is_certain() {
        let offered = |curves: Vec<Polyline>, ids: Vec<u32>| -> Option<Vec<usize>> {
            let e = selected_regions(&Sheet(curves), &Selection::Regions(ids)).unwrap_err();
            assert_eq!(e.code, code::CROSSING_CURVES);
            e.details
                .iter()
                .find(|x| x.code == code::SELECT_OUTER_CURVES)
                .map(|x| x.curves.clone())
        };
        let plate = || rect(0.0, 0.0, 100.0, 50.0);
        let pair = || [rect(20.0, 15.0, 45.0, 35.0), rect(40.0, 20.0, 70.0, 30.0)];
        // Crossing curves that are outer boundaries themselves number the regions: no offer.
        assert_eq!(offered(pair().to_vec(), vec![0]), None);
        let mut beside = vec![plate()];
        beside.extend(pair().map(|c| c.translated(v(200.0, 0.0)).unwrap()));
        assert_eq!(offered(beside, vec![0]), None);
        // A curve that crosses itself has no inside to count.
        let bowtie = Polyline::new(
            [(10.0, 10.0), (20.0, 20.0), (20.0, 10.0), (10.0, 20.0)]
                .iter()
                .map(|&(x, y)| Vertex::line(v(x, y)))
                .collect(),
            true,
        )
        .unwrap();
        assert_eq!(offered(vec![plate(), bowtie], vec![0]), None);
        // An island in the overlap of the two lies inside both: its depth is open.
        let mut island = vec![plate()];
        island.extend(pair());
        island.push(rect(41.0, 22.0, 44.0, 28.0));
        assert_eq!(offered(island, vec![0]), None);
        // An island in one of them is a region of its own after the plate's: both are offered,
        // and an index past the regions offers nothing.
        let with_island = || {
            let mut c = vec![plate()];
            c.extend(pair());
            c.push(rect(22.0, 17.0, 30.0, 25.0));
            c.push(rect(150.0, 0.0, 160.0, 10.0));
            c
        };
        assert_eq!(offered(with_island(), vec![0]), Some(vec![0]));
        assert_eq!(offered(with_island(), vec![1, 2]), Some(vec![3, 4]));
        assert_eq!(offered(with_island(), vec![3]), None);
    }

    #[test]
    fn many_crossings_are_counted_and_the_list_capped() {
        // A comb: 30 teeth across one bar, two places each.
        let mut curves = vec![rect(0.0, 0.0, 400.0, 2.0)];
        for k in 0..30 {
            let x = 5.0 + 10.0 * f64::from(k);
            curves.push(rect(x, -5.0, x + 3.0, 5.0));
        }
        let e = selected_regions(&Sheet(curves), &Selection::All).unwrap_err();
        assert_eq!(e.details.len(), LISTED_CROSSINGS);
        assert!(
            e.message.contains("the first of 120 places"),
            "{}",
            e.message
        );
    }
}
