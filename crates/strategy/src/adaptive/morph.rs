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
//! points lie opposite each other, as the curves of the papers do. The levels are chosen one
//! after the other, each the farthest towards the walls that keeps every point of it and of the
//! one before within the stepover of the other (and the last the walls), the constraint the
//! papers keep with their number of curves (M. Held, C. Spielberger, "A smooth spiral tool
//! path for high speed machining of 2D pockets", Computer-Aided Design 41 (2009) 539–550,
//! bound the distance between neighbouring loops the same way). The curves are traced with
//! marching squares (W. E. Lorensen, H. E. Cline, "Marching cubes", SIGGRAPH 1987, in its 2D
//! form), every crossing found by bisection on the exact distances, fitted with lines and
//! circular arcs within a tolerance (each arc the circle through three of the points,
//! elementary geometry), and their corners rounded with the morphological opening `rings` uses
//! (Pateloup, Duc and Ray 2004).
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
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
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
/// How far (mm) the lines and arcs fitted to a traced curve may pass from its points.
const SIMPLIFY_TOL: f64 = 0.01;
/// Two neighbouring curves may lie this share of the stepover farther apart than the
/// stepover: the rounding of the distances.
const GAP_SLACK: f64 = 1e-6;
/// The spacing of the samples of a curve whose distance to its neighbour is measured, as a
/// share of the grid's cell.
const GAP_SAMPLE: f64 = 0.25;
/// The shortest move (mm) of a morphed pass: shorter ones are merged into their neighbours
/// (`without_slivers`); a program writes coordinates to a thousandth of a millimetre.
const MIN_MOVE: f64 = 0.01;
/// How far (mm) a level curve keeps off the walls: the reduction's chords and the sampling
/// between the points of `room` stay within this.
const WALL_KEEP: f64 = 4.0 * SIMPLIFY_TOL;
/// Bisection steps for the next level: it is found to within 2⁻¹² of the function's range.
const LEVEL_STEPS: usize = 12;

/// The level curves of one region's level: the outer curve's distance and the walls'.
///
/// The function is evaluated at every node of the grid and at every bisection step, so what
/// does not depend on the point is computed once: the walls' boxes, and the outer curve's
/// moves in a [`Buckets`] index (M2l.4). Neither changes a value: a box only skips a wall that
/// cannot contain the point, and the index finds the same nearest distance as a scan of every
/// move ([`Buckets::nearest_inside`]).
struct Field<'a> {
    outer: &'a Region,
    /// The outer curve's moves, for the points the index does not cover.
    outer_edges: Vec<Piece>,
    /// `None` where the index would hold too many moves in one cell.
    outer_index: Option<Buckets>,
    /// Each wall with its box.
    walls: Vec<(&'a Region, Aabb2)>,
    wall_index: Buckets,
}

impl Field<'_> {
    /// The function's value at `p`: below 0 outside the outer curve, above 1 inside a wall,
    /// d_o / (d_o + d_w) between.
    fn value(&self, p: Vec2) -> f64 {
        let d_o = match self.outer_index.as_ref().and_then(|i| i.nearest_inside(p)) {
            Some(d) => d,
            None => self
                .outer_edges
                .iter()
                .map(|e| e.nearest(p).0)
                .fold(f64::INFINITY, f64::min),
        };
        if !self.outer.contains(p) {
            return -d_o - f64::MIN_POSITIVE;
        }
        let d_w = self.wall_index.nearest(p);
        if self
            .walls
            .iter()
            .any(|(g, bb)| bb.contains(p) && g.contains(p))
        {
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
        // At most as many cells as the grid has nodes (rule 3): checked before they are made.
        if nx.saturating_mul(ny) > MAX_NODES {
            return Err(Fail::TooLarge(
                "the morph's index of moves would have too many cells".into(),
            ));
        }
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

    /// The distance from `p` to the nearest move, exactly the least over every move, when `p`
    /// lies on the index's grid (where each ring of cells around `p`'s cell lies at least one
    /// cell farther); `None` off it, or without moves.
    fn nearest_inside(&self, p: Vec2) -> Option<f64> {
        let inside = p.x >= self.min.x
            && p.y >= self.min.y
            && p.x <= self.min.x + self.cell * self.nx as f64
            && p.y <= self.min.y + self.cell * self.ny as f64;
        (inside && !self.pieces.is_empty()).then(|| self.nearest(p))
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

/// The grid the curves inside `outer` are traced on with spacing `cell`: its lowest node and
/// its node counts along x and y, over the outer curve's box padded by two cells; `None` for
/// more than [`MAX_NODES`] nodes or a count that is not finite.
fn grid_size(outer: &Region, cell: f64) -> Option<(Vec2, usize, usize)> {
    let bb = outer.bbox();
    let pad = Vec2::new(2.0 * cell, 2.0 * cell);
    let (min, max) = (bb.min - pad, bb.max + pad);
    let count = |w: f64| (w / cell).ceil() + 1.0;
    let (fx, fy) = (count(max.x - min.x), count(max.y - min.y));
    if !(fx.is_finite() && fy.is_finite() && fx * fy <= MAX_NODES as f64) {
        return None;
    }
    Some((min, fx as usize, fy as usize))
}

/// The box around a move: its ends, and an arc's points farthest along the axes where they lie
/// on it.
fn piece_box(p: &Piece) -> (Vec2, Vec2) {
    let (mut lo, mut hi) = (p.seg.a.min(p.seg.b), p.seg.a.max(p.seg.b));
    if let Some(g) = p.seg.arc() {
        let r = g.radius;
        for d in [
            Vec2::new(r, 0.0),
            Vec2::new(-r, 0.0),
            Vec2::new(0.0, r),
            Vec2::new(0.0, -r),
        ] {
            let q = g.center + d;
            if p.nearest(q).0 <= 1e-9 * r.max(1.0) {
                lo = lo.min(q);
                hi = hi.max(q);
            }
        }
    }
    (lo, hi)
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
    // A grid of more nodes than MAX_NODES has no passes: decided before the indexes are built,
    // whose cells are no smaller than the grid's and lie within its box (rule 3: no allocation
    // sized by input beyond the cap).
    if grid_size(outer, cell).is_none() {
        return Ok(None);
    }
    let index_cell = (4.0 * over).max(cell);
    let field = Field {
        outer,
        outer_index: Buckets::new(outer_edges.clone(), index_cell).ok(),
        outer_edges,
        walls: walls.iter().map(|g| (g, g.bbox())).collect(),
        wall_index: Buckets::new(wall_edges, index_cell)?,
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
        let Some((min, nx, ny)) = grid_size(field.outer, cell) else {
            return Ok(None);
        };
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
        let mut pts = pts.to_vec();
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
        let vertices = fit_closed(&pts, SIMPLIFY_TOL);
        if vertices.len() < 2 {
            return Ok(None);
        }
        let Ok(poly) = Polyline::new(vertices, true) else {
            return Ok(None);
        };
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
                .filter_map(|g| without_slivers(g.outer()))
                .map(|pl| Route::of(&pl, !reverse))
                .filter(|r| !r.is_empty())
                .collect(),
        ))
    }
}

/// The closed curve `pl` without its moves shorter than [`MIN_MOVE`]: each such move's end is
/// merged into its start, which takes the next move's shape (the closing move's start is
/// dropped, the move before it then closing the curve). The rounding of a corner that is
/// almost straight leaves such slivers of arc, whose ends a program writes as the same point.
/// `None` where less than a curve is left.
fn without_slivers(pl: &Polyline) -> Option<Polyline> {
    let mut kept: Vec<Vertex> = Vec::with_capacity(pl.vertices().len());
    for v in pl.vertices() {
        match kept.last_mut() {
            Some(last) if (v.p - last.p).length() < MIN_MOVE => last.bulge = v.bulge,
            _ => kept.push(*v),
        }
    }
    // The closing move, from the last point back to the first.
    while kept.len() > 2 {
        let (Some(first), Some(last)) = (kept.first().copied(), kept.last().copied()) else {
            break;
        };
        if (first.p - last.p).length() >= MIN_MOVE {
            break;
        }
        // The move before the last now closes the curve, with its own shape.
        kept.pop();
    }
    if kept.len() < 2 {
        return None;
    }
    Polyline::new(kept, true).ok()
}

/// `pts`, the points of a closed curve, as lines and arcs within `tol` of every point: from
/// each point the longest run of points that a line or the circle through its ends and its
/// middle point holds within `tol` (found by doubling, then bisection) becomes one move.
fn fit_closed(pts: &[Vec2], tol: f64) -> Vec<Vertex> {
    let n = pts.len();
    let at = |k: usize| pts.get(k % n.max(1)).copied().unwrap_or(Vec2::ZERO);
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        // The run from i to j fits; j = i + 1 always does (a line between two points).
        let fits = |j: usize| move_of(&at, i, j, tol).is_some();
        let mut good = i + 1;
        let mut step = 2;
        // Every move ends at a point of the curve up to its start again (index n).
        while good + step <= n && fits(good + step) {
            good += step;
            step *= 2;
        }
        let (mut lo, mut hi) = (good, (good + step).min(n + 1));
        while hi > lo + 1 {
            let mid = (lo + hi) / 2;
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let bulge = move_of(&at, i, lo, tol).unwrap_or(0.0);
        out.push(if bulge == 0.0 {
            Vertex::line(at(i))
        } else {
            Vertex::arc(at(i), bulge)
        });
        i = lo;
    }
    out
}

/// The bulge of one move from point `i` to point `j` of `at` (indices past the end wrap round)
/// that holds every point between within `tol`: 0 for a line, else the arc through the middle
/// point. `None` when neither does.
fn move_of(at: &impl Fn(usize) -> Vec2, i: usize, j: usize, tol: f64) -> Option<f64> {
    let (a, b) = (at(i), at(j));
    let chord = b - a;
    let l = chord.length();
    if !(l.is_finite() && l > 0.0) {
        return None;
    }
    let line_ok = (i + 1..j).all(|k| {
        let p = at(k) - a;
        let along = p.dot(chord) / (l * l);
        (chord.cross(p) / l).abs() <= tol && (-1e-9..=1.0 + 1e-9).contains(&along)
    });
    if line_ok {
        return Some(0.0);
    }
    if j < i + 2 {
        return None;
    }
    let m = at((i + j) / 2);
    // The circle through a, m and b.
    let (u, w) = (m - a, b - a);
    let den = 2.0 * u.cross(w);
    if !(den.is_finite() && den.abs() > 1e-12) {
        return None;
    }
    let c = a + (u.perp() * w.dot(w) - w.perp() * u.dot(u)) * (1.0 / den);
    let r = (a - c).length();
    if !(r.is_finite() && r > 0.0) {
        return None;
    }
    let ccw = u.cross(w) > 0.0;
    let ang = |p: Vec2| {
        let q = p - c;
        m::atan2(q.y, q.x)
    };
    let a0 = ang(a);
    let turn = |p: Vec2| {
        let d = ang(p) - a0;
        let d = if ccw { d } else { -d };
        d.rem_euclid(2.0 * m::PI)
    };
    let sweep = turn(b);
    if !(sweep > 0.0 && sweep < 1.5 * m::PI) {
        return None;
    }
    let mut last = 0.0;
    for k in i + 1..j {
        let p = at(k);
        let tk = turn(p);
        if ((p - c).length() - r).abs() > tol || tk < last || tk > sweep {
            return None;
        }
        last = tk;
    }
    let signed = if ccw { sweep } else { -sweep };
    Some(m::tan(signed / 4.0))
}

#[cfg(test)]
mod tests;
