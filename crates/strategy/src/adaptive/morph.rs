//! Morphed passes of a level open beside the stock: one family of closed curves that changes
//! shape step by step from the stock's outline to the part's walls.
//!
//! Source: the passes are level curves of a function that is 0 on the outer boundary and 1 on
//! the islands, as in M. B. Bieterman, D. R. Sandstrom, "A curvilinear tool-path method for
//! pocket machining", ASME Journal of Manufacturing Science and Engineering 125 (2003)
//! 709–715 (there the solution of an elliptic boundary-value problem), and the morphed
//! pattern between an outer contour and an inner one of S. Banerjee, H.-Y. Feng, E. V.
//! Bordatchev, "Process planning for floor machining of 2½D pockets based on a morphed spiral
//! tool path pattern", Computers & Industrial Engineering 63 (2012) 971–979. Here the
//! function is the ratio of distances f = d_o / (d_o + d_w), d_o the distance to the outer
//! curve and d_w the distance to the walls: it is 0 on the one and 1 on the other, and between
//! them its level curves lie the local width (d_o + d_w) over n apart where the two nearest
//! points lie opposite each other, as the curves of the papers do. The levels are spaced so that
//! no two neighbouring curves (nor the outermost and the outer curve, nor the innermost and the
//! walls) are farther apart than the stepover, the constraint the papers keep with their
//! number of curves, and halved where they are (M. Held, C. Spielberger, "A smooth spiral tool
//! path for high speed machining of 2D pockets", Computer-Aided Design 41 (2009) 539–550,
//! bound the distance between neighbouring loops the same way). The curves are traced with
//! marching squares (W. E. Lorensen, H. E. Cline, "Marching cubes", SIGGRAPH 1987, in its 2D
//! form), every crossing found by bisection on the exact distances, reduced with D. Douglas
//! and T. Peucker, "Algorithms for the reduction of the number of points required to represent
//! a digitized line or its caricature", Cartographica 10(2) 1973, and their corners rounded
//! with the morphological opening `rings` uses (Pateloup, Duc and Ray 2004).
//!
//! **What they replace.** On a level open beside the stock the passes around the stock's
//! outline are offsets of the outline, cut apart where the part stands, and the band they leave
//! along the walls is the region's own passes' (`super`'s module note): two families that meet
//! in crescents, the first pass along a wall often at full width. The morphed curves go from
//! the outer curve to the walls in one family: each a closed curve around the part, linked to
//! the next by the lead of `Level::warm`, so a level that holds them is cut in one chain. The
//! pass along the walls stays the region's own (ring 0), at most the stepover inside the
//! innermost curve, so what the walls' passes reach is unchanged.
//!
//! **The outer curve** is the first pass around the stock's outline when it lies whole in the
//! zone and clear of the part, else the pass in air beside the stock (the part then reaches
//! into the band of the first). It is itself the first of the passes.
//!
//! **Where it does not apply** the function returns `None` and the level keeps its other plans:
//! no part inside the outer curve, a part that crosses it, a level curve whose higher side is
//! outside it (a dip of the function, between islands far from the stock's edge), a curve that
//! leaves the zone, or more curves than the caps allow. The plan of a level from these passes is
//! one of the candidates `zlevel` weighs by `cost`; nothing is cut that the walk has not measured
//! within the engagement limit.

use super::Fail;
use super::MAX_ENTRIES;
use super::MAX_RINGS;
use super::Pieces;
use super::path::Piece;
use super::path::Route;
use super::path::Zone;
use super::path::boundary;
use pathcraft_geom::Cancel;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use std::collections::BTreeMap;

/// The grid's spacing as a share of the stepover.
const CELL_SHARE: f64 = 0.25;
/// Most nodes of the grid the curves are traced on.
const MAX_NODES: usize = 4_000_000;
/// Most points of one traced curve.
const MAX_LOOP_POINTS: usize = 1_000_000;
/// How close (mm) the bisection finds a crossing on a cell edge.
const CROSS_TOL: f64 = 1e-9;
/// Most bisection steps for a crossing.
const CROSS_STEPS: usize = 64;
/// The tolerance (mm) of the Douglas–Peucker reduction of a traced curve.
const SIMPLIFY_TOL: f64 = 0.01;
/// Two neighbouring curves may lie this share of the stepover farther apart than the
/// stepover: the rounding of the distances.
const GAP_SLACK: f64 = 1e-6;
/// The spacing of the samples of a curve whose distance to its neighbour is measured, as a
/// share of the grid's cell.
const GAP_SAMPLE: f64 = 0.25;
/// How far (mm) a level curve keeps off the walls: the reduction's chords and the sampling
/// between the points of `room` stay within this.
const WALL_KEEP: f64 = 4.0 * SIMPLIFY_TOL;
/// Bisection steps for the next level: it is found to within 2⁻¹² of the function's range.
const LEVEL_STEPS: usize = 12;

/// The level curves of one region's level: the outer curve's distance and the walls'.
struct Field<'a> {
    outer: &'a Region,
    outer_edges: Vec<Piece>,
    walls: &'a [Region],
    wall_index: Buckets,
}

impl Field<'_> {
    /// The function's value at `p`: below 0 outside the outer curve, above 1 inside a wall,
    /// d_o / (d_o + d_w) between.
    fn value(&self, p: Vec2) -> f64 {
        let d_o = self
            .outer_edges
            .iter()
            .map(|e| e.nearest(p).0)
            .fold(f64::INFINITY, f64::min);
        if !self.outer.contains(p) {
            return -d_o - f64::MIN_POSITIVE;
        }
        let d_w = self.wall_index.nearest(p);
        if self.walls.iter().any(|g| {
            let bb = g.bbox();
            bb.contains(p) && g.contains(p)
        }) {
            return 1.0 + d_w + f64::EPSILON;
        }
        let sum = d_o + d_w;
        if sum > 0.0 { d_o / sum } else { 0.5 }
    }
}

/// A uniform grid of boxes over boundary moves, for the nearest of them.
struct Buckets {
    pieces: Vec<Piece>,
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl Buckets {
    fn new(pieces: Vec<Piece>, cell: f64) -> Result<Buckets, Fail> {
        let boxes: Vec<(Vec2, Vec2)> = pieces.iter().map(piece_box).collect();
        let lo = boxes
            .iter()
            .map(|b| b.0)
            .reduce(Vec2::min)
            .unwrap_or(Vec2::ZERO);
        let hi = boxes
            .iter()
            .map(|b| b.1)
            .reduce(Vec2::max)
            .unwrap_or(Vec2::ZERO);
        let count = |w: f64| ((w / cell).floor() + 1.0).clamp(1.0, 4096.0) as usize;
        let (nx, ny) = (count(hi.x - lo.x), count(hi.y - lo.y));
        let mut cells = vec![Vec::new(); nx.saturating_mul(ny)];
        for (i, (a, b)) in boxes.iter().enumerate() {
            let (i0, j0) = Self::index(lo, cell, nx, ny, *a);
            let (i1, j1) = Self::index(lo, cell, nx, ny, *b);
            for j in j0..=j1 {
                for k in i0..=i1 {
                    if let Some(c) = cells.get_mut(j * nx + k) {
                        if c.len() >= MAX_ENTRIES * 64 {
                            return Err(Fail::TooLarge(
                                "too many wall moves in one cell of the morph's index".into(),
                            ));
                        }
                        c.push(i as u32);
                    }
                }
            }
        }
        Ok(Buckets {
            pieces,
            min: lo,
            cell,
            nx,
            ny,
            cells,
        })
    }

    fn index(min: Vec2, cell: f64, nx: usize, ny: usize, p: Vec2) -> (usize, usize) {
        let f = |v: f64, n: usize| {
            if v.is_finite() {
                (v / cell).floor().clamp(0.0, (n - 1) as f64) as usize
            } else {
                0
            }
        };
        (f(p.x - min.x, nx), f(p.y - min.y, ny))
    }

    /// The distance from `p` to the nearest move; infinite without moves.
    fn nearest(&self, p: Vec2) -> f64 {
        if self.pieces.is_empty() {
            return f64::INFINITY;
        }
        let (ci, cj) = Self::index(self.min, self.cell, self.nx, self.ny, p);
        // How far `p` lies outside the grid: the rings below start that far away.
        let out = Vec2::new(
            (self.min.x - p.x)
                .max(p.x - (self.min.x + self.cell * self.nx as f64))
                .max(0.0),
            (self.min.y - p.y)
                .max(p.y - (self.min.y + self.cell * self.ny as f64))
                .max(0.0),
        )
        .length();
        let mut best = f64::INFINITY;
        let most = self.nx.max(self.ny);
        for k in 0..=most {
            // Everything in ring k + 1 or beyond lies at least k cells from `p`'s cell.
            if best <= out + self.cell * k.saturating_sub(1) as f64 {
                break;
            }
            let (i0, i1) = (ci.saturating_sub(k), (ci + k).min(self.nx - 1));
            let (j0, j1) = (cj.saturating_sub(k), (cj + k).min(self.ny - 1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let edge = i + k == ci || i == ci + k || j + k == cj || j == cj + k;
                    if !edge {
                        continue;
                    }
                    for &e in self
                        .cells
                        .get(j * self.nx + i)
                        .map_or(&[][..], Vec::as_slice)
                    {
                        if let Some(piece) = self.pieces.get(e as usize) {
                            best = best.min(piece.nearest(p).0);
                        }
                    }
                }
            }
        }
        best
    }
}

/// A box around a move (an arc's whole circle).
fn piece_box(p: &Piece) -> (Vec2, Vec2) {
    match p.seg.arc() {
        Some(g) => {
            let d = Vec2::new(g.radius, g.radius);
            (g.center - d, g.center + d)
        }
        None => (p.seg.a.min(p.seg.b), p.seg.a.max(p.seg.b)),
    }
}

/// The morphed passes (see the module note): the outer curve and then the level curves from
/// it towards the walls, each level's curves as whole closed pieces, each travelled with the
/// walls' side on its right (`reverse`: on its left). `outer` is the outer curve (the first
/// pass around the stock, or the pass in air beside it), `zone` the tool-centre zone, `over`
/// the stepover (mm), `rho` the corner radius of the passes, `step` the spacing at which a
/// curve is checked to lie in the zone. `None` where the passes do not apply.
#[allow(clippy::too_many_arguments)]
pub(super) fn passes(
    outer: &Region,
    zone_regions: &[Region],
    zone: &Zone,
    over: f64,
    rho: f64,
    step: f64,
    reverse: bool,
    cancel: &Cancel,
) -> Result<Option<Vec<Pieces>>, Fail> {
    if !(over.is_finite() && over > 0.0 && rho.is_finite() && rho >= 0.0) {
        return Ok(None);
    }
    // The walls inside the outer curve: what of it the zone leaves out.
    let walls = pathcraft_geom::difference(
        std::slice::from_ref(outer),
        zone_regions,
        OffsetLimits::default(),
    )?;
    if walls.is_empty() {
        return Ok(None);
    }
    let outer_edges = boundary(std::slice::from_ref(outer));
    // The part may not cross the outer curve: the walls lie inside it, apart from it.
    let wall_edges = boundary(&walls);
    let touches = |e: &Piece| {
        let mid = e.point(0.5);
        outer_edges.iter().any(|o| o.nearest(mid).0 < over * 1e-3)
    };
    if wall_edges.iter().any(touches) {
        return Ok(None);
    }
    let cell = over * CELL_SHARE;
    let field = Field {
        outer,
        outer_edges,
        walls: &walls,
        wall_index: Buckets::new(wall_edges, (4.0 * over).max(cell))?,
    };
    let Some(grid) = Grid::new(&field, cell, cancel)? else {
        return Ok(None);
    };
    let outer_route = vec![Route::of(outer.outer(), !reverse)];
    let wall_routes: Vec<Route> = walls
        .iter()
        .flat_map(|g| std::iter::once(g.outer()).chain(g.holes()))
        .map(|b| Route::of(b, false))
        .collect();
    // Two sets of curves are near enough when no point of either lies farther than the
    // stepover from the other. The distance to a curve changes no faster than the point moves,
    // so between two samples `sample` apart it exceeds theirs by at most half that.
    let sample = cell * GAP_SAMPLE;
    let near = |a: &[Route], b: &[Route]| -> Result<bool, Fail> {
        let g = gap(a, b, sample)?.max(gap(b, a, sample)?);
        Ok(g + 0.5 * sample <= over * (1.0 + GAP_SLACK))
    };
    // The levels from the outer curve in: each the farthest towards the walls that is still
    // near enough to the one before (by bisection on the level), until the walls are.
    let mut levels: Vec<Vec<Route>> = vec![outer_route];
    let mut t0 = 0.0;
    loop {
        cancel.check().map_err(|_| Fail::Cancelled)?;
        let Some(cur) = levels.last() else {
            return Ok(None);
        };
        if near(cur, &wall_routes)? {
            break;
        }
        if levels.len() > MAX_RINGS {
            return Ok(None);
        }
        let (mut lo, mut hi) = (t0, 1.0);
        let mut best: Option<(f64, Vec<Route>)> = None;
        for _ in 0..LEVEL_STEPS {
            let mid = 0.5 * (lo + hi);
            let Some(curves) = grid.curves(&field, mid, rho, reverse, cancel)? else {
                return Ok(None);
            };
            if near(cur, &curves)? && room(&curves, &field.wall_index, cell) >= WALL_KEEP {
                lo = mid;
                best = Some((mid, curves));
            } else {
                hi = mid;
            }
        }
        let Some((t, curves)) = best else {
            return Ok(None);
        };
        t0 = t;
        levels.push(curves);
    }
    // The walls are the region's own pass; the levels are cut from the outer curve in.
    let mut out = Vec::new();
    for curves in levels {
        let mut pieces: Pieces = Vec::new();
        for c in curves {
            if c.is_empty() {
                continue;
            }
            let segs: Vec<_> = c.segments().collect();
            if !zone.holds(&segs, step) {
                return Ok(None);
            }
            pieces.push((c, true));
        }
        if !pieces.is_empty() {
            out.push(pieces);
        }
    }
    Ok(Some(out))
}

/// The smallest distance (mm) from a point of `curves` (sampled about `step` apart) to the
/// moves of `index`.
fn room(curves: &[Route], index: &Buckets, step: f64) -> f64 {
    let mut least = f64::INFINITY;
    for r in curves {
        let len = r.len();
        let n = (len / step).ceil().clamp(1.0, MAX_LOOP_POINTS as f64) as usize;
        for k in 0..n {
            if let Some((p, _)) = r.at(len * k as f64 / n as f64) {
                least = least.min(index.nearest(p));
            }
        }
    }
    least
}

/// The largest distance (mm) from a point of `from` (sampled about `step` apart) to `to`.
fn gap(from: &[Route], to: &[Route], step: f64) -> Result<f64, Fail> {
    let pieces: Vec<Piece> = to.iter().flat_map(|r| r.pieces.iter().copied()).collect();
    let index = Buckets::new(pieces, (16.0 * step).max(1e-3))?;
    let mut most: f64 = 0.0;
    for r in from {
        let len = r.len();
        let n = (len / step).ceil().clamp(1.0, MAX_LOOP_POINTS as f64) as usize;
        for k in 0..n {
            if let Some((p, _)) = r.at(len * k as f64 / n as f64) {
                most = most.max(index.nearest(p));
            }
        }
    }
    Ok(most)
}

/// The function on a grid over the outer curve.
struct Grid {
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    values: Vec<f64>,
}

impl Grid {
    fn new(field: &Field<'_>, cell: f64, cancel: &Cancel) -> Result<Option<Grid>, Fail> {
        let bb = field.outer.bbox();
        let pad = Vec2::new(2.0 * cell, 2.0 * cell);
        let (min, max) = (bb.min - pad, bb.max + pad);
        let count = |w: f64| (w / cell).ceil() + 1.0;
        let (fx, fy) = (count(max.x - min.x), count(max.y - min.y));
        if !(fx.is_finite() && fy.is_finite() && fx * fy <= MAX_NODES as f64) {
            return Ok(None);
        }
        let (nx, ny) = (fx as usize, fy as usize);
        let mut values = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            cancel.check().map_err(|_| Fail::Cancelled)?;
            for i in 0..nx {
                let p = Vec2::new(min.x + cell * i as f64, min.y + cell * j as f64);
                values.push(field.value(p));
            }
        }
        Ok(Some(Grid {
            min,
            cell,
            nx,
            ny,
            values,
        }))
    }

    fn node(&self, i: usize, j: usize) -> Vec2 {
        Vec2::new(
            self.min.x + self.cell * i as f64,
            self.min.y + self.cell * j as f64,
        )
    }

    fn at(&self, i: usize, j: usize) -> f64 {
        self.values.get(j * self.nx + i).copied().unwrap_or(-1.0)
    }

    /// The closed level curves f = `t`, their corners rounded with `rho`, each with the higher
    /// side on its right (`reverse`: left). `None` where a curve does not close or has its
    /// higher side outside.
    fn curves(
        &self,
        field: &Field<'_>,
        t: f64,
        rho: f64,
        reverse: bool,
        cancel: &Cancel,
    ) -> Result<Option<Vec<Route>>, Fail> {
        // The crossing on each cell edge, by edge id: 2·node for the edge to +x, 2·node + 1
        // for the edge to +y.
        let mut cross: BTreeMap<usize, Vec2> = BTreeMap::new();
        let mut crossing = |id: usize, a: Vec2, b: Vec2, fa: f64| -> Vec2 {
            *cross.entry(id).or_insert_with(|| {
                let (mut lo, mut hi) = (a, b);
                let below = fa <= t;
                for _ in 0..CROSS_STEPS {
                    if (hi - lo).length() <= CROSS_TOL {
                        break;
                    }
                    let mid = (lo + hi) * 0.5;
                    if (field.value(mid) <= t) == below {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                (lo + hi) * 0.5
            })
        };
        // Each cell's pieces as pairs of edge ids; the points by id.
        let mut links: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut points: BTreeMap<usize, Vec2> = BTreeMap::new();
        for j in 0..self.ny.saturating_sub(1) {
            cancel.check().map_err(|_| Fail::Cancelled)?;
            for i in 0..self.nx.saturating_sub(1) {
                let v = [
                    self.at(i, j),
                    self.at(i + 1, j),
                    self.at(i + 1, j + 1),
                    self.at(i, j + 1),
                ];
                let above = v.map(|x| x > t);
                if above.iter().all(|&a| a) || above.iter().all(|&a| !a) {
                    continue;
                }
                let n = |a: usize, b: usize| (j + b) * self.nx + i + a;
                // The cell's edges counter-clockwise: bottom, right, top, left, each with its
                // ends (as corner indices) and its id.
                let edges = [
                    (0usize, 1usize, 2 * n(0, 0)),
                    (1, 2, 2 * n(1, 0) + 1),
                    (3, 2, 2 * n(0, 1)),
                    (0, 3, 2 * n(0, 0) + 1),
                ];
                let corner = |c: usize| match c {
                    0 => self.node(i, j),
                    1 => self.node(i + 1, j),
                    2 => self.node(i + 1, j + 1),
                    _ => self.node(i, j + 1),
                };
                let mut on = Vec::with_capacity(4);
                for &(a, b, id) in &edges {
                    let (Some(&ua), Some(&ub), Some(&fa)) = (above.get(a), above.get(b), v.get(a))
                    else {
                        continue;
                    };
                    if ua != ub {
                        let p = crossing(id, corner(a), corner(b), fa);
                        points.insert(id, p);
                        on.push(id);
                    }
                }
                let pairs: Vec<(usize, usize)> = match *on.as_slice() {
                    [a, b] => vec![(a, b)],
                    [a, b, c, d] => {
                        // A saddle: the centre decides which corners are joined.
                        let centre = field.value(self.node(i, j) + Vec2::new(0.5, 0.5) * self.cell);
                        let first_above = above.first().copied().unwrap_or(false);
                        if (centre > t) == first_above {
                            // The first corner's side spans the centre: cut off the others.
                            vec![(a, b), (c, d)]
                        } else {
                            vec![(d, a), (b, c)]
                        }
                    }
                    _ => return Ok(None),
                };
                for (a, b) in pairs {
                    links.entry(a).or_default().push(b);
                    links.entry(b).or_default().push(a);
                }
            }
        }
        // Chain the pieces into closed curves.
        let mut used: BTreeMap<usize, bool> = BTreeMap::new();
        let mut out = Vec::new();
        for &start in links.keys() {
            if used.contains_key(&start) {
                continue;
            }
            let mut ids = vec![start];
            used.insert(start, true);
            let mut prev = usize::MAX;
            let mut cur = start;
            loop {
                let next = links.get(&cur).and_then(|l| {
                    l.iter()
                        .copied()
                        .find(|&x| x != prev && !used.contains_key(&x))
                });
                match next {
                    Some(x) => {
                        used.insert(x, true);
                        ids.push(x);
                        if ids.len() > MAX_LOOP_POINTS {
                            return Ok(None);
                        }
                        prev = cur;
                        cur = x;
                    }
                    None => break,
                }
            }
            // A closed curve ends next to its start.
            let closes = links.get(&cur).is_some_and(|l| l.contains(&start));
            if !closes || ids.len() < 3 {
                return Ok(None);
            }
            let pts: Vec<Vec2> = ids
                .iter()
                .filter_map(|id| points.get(id).copied())
                .collect();
            let Some(curve) = self.closed_curve(field, t, &pts, rho, reverse)? else {
                return Ok(None);
            };
            out.extend(curve);
        }
        Ok(Some(out))
    }

    /// The traced points `pts` of one closed level curve as routes: reduced, the higher side
    /// put inside (`None` where it is outside), corners rounded with `rho`, travelled with the
    /// inside on the right (`reverse`: left).
    fn closed_curve(
        &self,
        field: &Field<'_>,
        t: f64,
        pts: &[Vec2],
        rho: f64,
        reverse: bool,
    ) -> Result<Option<Vec<Route>>, Fail> {
        let mut pts = simplify_closed(pts, SIMPLIFY_TOL);
        if pts.len() < 3 {
            return Ok(None);
        }
        // Counter-clockwise, then the higher side must be on the left (inside).
        let area: f64 = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .map(|(a, b)| a.cross(*b))
            .sum();
        if area < 0.0 {
            pts.reverse();
        }
        let (Some(&a), Some(&b)) = (pts.first(), pts.get(1)) else {
            return Ok(None);
        };
        let d = b - a;
        let len = d.length();
        if len <= 0.0 {
            return Ok(None);
        }
        let probe = (a + b) * 0.5 + d.perp() * (0.25 * self.cell / len);
        if field.value(probe) <= t {
            return Ok(None);
        }
        let poly = Polyline::new(pts.into_iter().map(Vertex::line).collect(), true)?;
        let region = Region::new(poly, Vec::new())?;
        let rounded = if rho > 0.0 {
            let mut out = Vec::new();
            for g in region.offset(-rho, OffsetLimits::default())? {
                out.extend(g.offset(rho, OffsetLimits::default())?);
            }
            out
        } else {
            vec![region]
        };
        Ok(Some(
            rounded
                .iter()
                .map(|g| Route::of(g.outer(), !reverse))
                .filter(|r| !r.is_empty())
                .collect(),
        ))
    }
}

/// `pts`, a closed curve, with the points dropped that lie within `tol` of the chord between
/// the points kept around them (Douglas and Peucker).
fn simplify_closed(pts: &[Vec2], tol: f64) -> Vec<Vec2> {
    let n = pts.len();
    if n < 4 {
        return pts.to_vec();
    }
    // Split at the first point and the point farthest from it.
    let Some(&p0) = pts.first() else {
        return Vec::new();
    };
    let far = pts
        .iter()
        .enumerate()
        .map(|(i, p)| ((*p - p0).length(), i))
        .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
        .1;
    let mut keep = vec![false; n];
    if let Some(k) = keep.get_mut(0) {
        *k = true;
    }
    if let Some(k) = keep.get_mut(far) {
        *k = true;
    }
    let mut todo = vec![(0usize, far), (far, n)];
    while let Some((i, j)) = todo.pop() {
        if j <= i + 1 {
            continue;
        }
        let (Some(&a), Some(&b)) = (pts.get(i), pts.get(j % n)) else {
            continue;
        };
        let ab = b - a;
        let l = ab.length();
        let mut best = (0.0, i);
        for k in i + 1..j {
            let Some(&p) = pts.get(k) else { continue };
            let d = if l > 0.0 {
                (ab.cross(p - a) / l).abs()
            } else {
                (p - a).length()
            };
            if d > best.0 {
                best = (d, k);
            }
        }
        if best.0 > tol {
            if let Some(k) = keep.get_mut(best.1) {
                *k = true;
            }
            todo.push((i, best.1));
            todo.push((best.1, j));
        }
    }
    pts.iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

#[cfg(test)]
mod tests;
