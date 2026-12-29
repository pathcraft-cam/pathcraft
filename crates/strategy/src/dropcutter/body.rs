//! The tool above its flutes as drop-cutter sections: the shank from `flute_length` up and each
//! holder section from its `z0` up, each a flat end mill whose lowest point lies `offset` above
//! the tip; grids of the highest point per cell (the part's, and the in-process material's
//! bounds) that tell cheaply where a section cannot touch them; and the material the sections
//! must clear besides the part ([`Material`]).
//!
//! Source: the inverse-tool-offset formulation of the drop-cutter (B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998): with the tip at height
//! h the tool's lower envelope over the plane is `h + L(ρ)`, `L` the lowest point of the tool at
//! the distance ρ from its axis, so the cutter-location height is the largest `p.z − L(ρ)` over
//! the part points p. For a tool made of pieces stacked along its axis `L` is the smallest of
//! the pieces' envelopes, so the height is the largest of the pieces' own drop heights, each
//! less its offset above the tip. A holder frustum that widens upwards lies inside the stack of
//! flat discs, each from its slab's bottom up with the frustum's diameter at its slab's top (a
//! staircase outside the cone: the envelope it gives is never above the frustum's); one that
//! narrows upwards shows its bottom face to the part below, a flat disc of `d0`. The skip test
//! is the bound `drop ≤ max p.z` of a flat-bottomed piece, with the maximum taken per cell of a
//! uniform grid (a bounding-volume test, as in the BVH's pruning), and of coarser grids over it
//! (a max-pyramid, as in hierarchical Z-buffering: N. Greene, M. Kass, G. Miller, "Hierarchical
//! Z-buffer visibility", SIGGRAPH 1993). The material is the Z-map of the in-process stock of
//! the same book's cutting-simulation chapter (after R. O. Anderson, "Detecting and eliminating
//! collisions in NC machining", Computer-Aided Design 10(4), 1978), bounded per cell.

use pathcraft_geom::Vec2;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// The radius step (mm) of the staircase that bounds a widening holder frustum.
const HOLDER_STEP: f64 = 1.0;
/// The most discs per holder section; a wider frustum takes coarser steps (still outside it).
const MAX_SLABS: usize = 16;
/// The most holder sections a tool may have (AGENTS.md rule 3).
pub const MAX_HOLDER_SECTIONS: usize = 64;
/// Cells per side of the height grid.
const GRID_CELLS: usize = 128;
/// The most cell visits building the grid may make; beyond it the grid is one cell (the part's
/// highest point everywhere), which is slower to use but never wrong.
pub(crate) const MAX_GRID_WORK: usize = 50_000_000;

/// Which part of the tool a section is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shank,
    Holder,
}

/// A piece of the tool above its flutes: `cutter`'s lowest point lies `offset` above the tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub cutter: Cutter,
    pub offset: f64,
    pub kind: Kind,
}

/// The pieces of `tool` above its flutes, from the tip upwards: the shank (a column of
/// `shank_d` from `flute_length` up) and the holder sections. `Err` with the problem when the
/// holder has more than [`MAX_HOLDER_SECTIONS`] sections.
pub fn pieces(tool: &Tool) -> Result<Vec<Piece>, String> {
    if tool.holder.len() > MAX_HOLDER_SECTIONS {
        return Err(format!(
            "the holder has {} sections; at most {MAX_HOLDER_SECTIONS} are supported",
            tool.holder.len()
        ));
    }
    let mut out = vec![Piece {
        cutter: Cutter::Flat { d: tool.shank_d },
        offset: tool.flute_length,
        kind: Kind::Shank,
    }];
    for h in &tool.holder {
        let (r0, r1) = (h.d0 / 2.0, h.d1 / 2.0);
        if r1 <= r0 {
            out.push(Piece {
                cutter: Cutter::Flat { d: h.d0 },
                offset: h.z0,
                kind: Kind::Holder,
            });
            continue;
        }
        let n = (((r1 - r0) / HOLDER_STEP).ceil() as usize).clamp(1, MAX_SLABS);
        for i in 0..n {
            let t0 = i as f64 / n as f64;
            let t1 = (i + 1) as f64 / n as f64;
            out.push(Piece {
                cutter: Cutter::Flat {
                    d: h.d0 + (h.d1 - h.d0) * t1,
                },
                offset: h.z0 + (h.z1 - h.z0) * t0,
                kind: Kind::Holder,
            });
        }
    }
    Ok(out)
}

/// The highest point per cell of a uniform grid over a plan (the part's, or the in-process
/// material's), and of the coarser grids above it (each cell the highest of the 2 × 2 cells
/// below it), so that a query touches a bounded number of cells whatever its radius.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightGrid {
    min: Vec2,
    /// The finest cell's sides (mm); infinite for a grid of one cell.
    cell: Vec2,
    /// From the finest: cells across, cells down, the heights row by row.
    levels: Vec<(usize, usize, Vec<f64>)>,
    /// The highest point.
    pub max: f64,
}

/// The cells per side a skip query may span on the level it uses.
const QUERY_CELLS: f64 = 8.0;
/// A disc query uses the coarsest level whose cells are at most its radius over this (or the
/// finest level): the cells it takes reach at most a cell's diagonal beyond the disc.
const DISC_CELLS: f64 = 32.0;

impl HeightGrid {
    /// One cell at `max` everywhere.
    fn one(min: Vec2, max: f64) -> HeightGrid {
        HeightGrid {
            min,
            cell: Vec2::new(f64::INFINITY, f64::INFINITY),
            levels: vec![(1, 1, vec![max])],
            max,
        }
    }

    /// The grid of `mesh` (every triangle raises the cells its plan box overlaps to its highest
    /// corner).
    pub fn new(mesh: &Mesh) -> HeightGrid {
        let b = mesh.bbox();
        let (min, size) = (b.min.xy(), b.max.xy() - b.min.xy());
        let span = size.x.max(size.y);
        let max = b.max.z;
        if !(span.is_finite() && span > 0.0 && max.is_finite()) {
            return HeightGrid::one(min, max);
        }
        let side = span / GRID_CELLS as f64;
        let cell = Vec2::new(side, side);
        let n = |s: f64| ((s / side).ceil() as usize).clamp(1, GRID_CELLS);
        let (nx, ny) = (n(size.x), n(size.y));
        let mut top = vec![f64::NEG_INFINITY; nx * ny];
        let mut work = 0usize;
        for t in mesh.iter_triangles() {
            let lo = Vec2::new(
                t[0].x.min(t[1].x).min(t[2].x),
                t[0].y.min(t[1].y).min(t[2].y),
            );
            let hi = Vec2::new(
                t[0].x.max(t[1].x).max(t[2].x),
                t[0].y.max(t[1].y).max(t[2].y),
            );
            let z = t[0].z.max(t[1].z).max(t[2].z);
            let (i0, i1, j0, j1) = range(min, cell, nx, ny, lo, hi);
            work = work.saturating_add((i1 - i0 + 1) * (j1 - j0 + 1));
            if work > MAX_GRID_WORK {
                return HeightGrid::one(min, max);
            }
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if let Some(c) = top.get_mut(j * nx + i) {
                        *c = c.max(z);
                    }
                }
            }
        }
        HeightGrid::pyramid(min, cell, nx, ny, top, max)
    }

    /// The grid of `nx` × `ny` cells of sides `cell` from `min`, cell (i, j) at `tops[j·nx + i]`
    /// (a missing or non-finite value counts as `fallback`, which must lie at or above it).
    pub fn from_cells(
        min: Vec2,
        cell: Vec2,
        nx: usize,
        ny: usize,
        tops: &[f64],
        fallback: f64,
    ) -> HeightGrid {
        let ok = cell.x.is_finite() && cell.y.is_finite() && cell.x > 0.0 && cell.y > 0.0;
        if !ok || nx == 0 || ny == 0 || nx.checked_mul(ny).is_none() {
            return HeightGrid::one(min, fallback);
        }
        let top: Vec<f64> = (0..nx * ny)
            .map(|k| {
                tops.get(k)
                    .copied()
                    .filter(|v| v.is_finite())
                    .unwrap_or(fallback)
            })
            .collect();
        let max = top.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        HeightGrid::pyramid(min, cell, nx, ny, top, max)
    }

    fn pyramid(min: Vec2, cell: Vec2, nx: usize, ny: usize, top: Vec<f64>, max: f64) -> HeightGrid {
        let mut levels = vec![(nx, ny, top)];
        while let Some((nx, ny, top)) = levels.last()
            && (*nx > 1 || *ny > 1)
        {
            let (cx, cy) = (nx.div_ceil(2), ny.div_ceil(2));
            let mut up = vec![f64::NEG_INFINITY; cx * cy];
            for j in 0..*ny {
                for i in 0..*nx {
                    if let (Some(&h), Some(c)) =
                        (top.get(j * nx + i), up.get_mut(j / 2 * cx + i / 2))
                    {
                        *c = c.max(h);
                    }
                }
            }
            levels.push((cx, cy, up));
        }
        HeightGrid {
            min,
            cell,
            levels,
            max,
        }
    }

    /// Whether the square around the disc of radius `r` about `p` misses the grid's plan box.
    fn misses(&self, p: Vec2, r: f64) -> bool {
        let Some((nx, ny, _)) = self.levels.first() else {
            return false;
        };
        if !(self.cell.x.is_finite() && self.cell.y.is_finite()) {
            return false;
        }
        let far = self.min + Vec2::new(*nx as f64 * self.cell.x, *ny as f64 * self.cell.y);
        let (lo, hi) = (p - Vec2::new(r, r), p + Vec2::new(r, r));
        !(hi.x >= self.min.x && hi.y >= self.min.y && lo.x <= far.x && lo.y <= far.y)
    }

    /// An upper bound of the height within `r` of `p`: the highest cell the square around the
    /// disc overlaps, on the finest level where it spans at most [`QUERY_CELLS`] cells per
    /// side; `None` when the square misses the grid's plan box.
    pub fn max_within(&self, p: Vec2, r: f64) -> Option<f64> {
        self.query(p, r, QUERY_CELLS, false)
    }

    /// An upper bound of the height within `r` of `p`, closer than [`HeightGrid::max_within`]:
    /// the highest cell that meets the disc, on a level whose cells are at most `r /`
    /// [`DISC_CELLS`] where the grid has one; `None` when the disc's square misses the grid.
    pub fn max_in_disc(&self, p: Vec2, r: f64) -> Option<f64> {
        self.query(p, r, DISC_CELLS, true)
    }

    /// [`Material::max_beyond`] over this grid: the highest cell that shares area with the
    /// half disc, on a level whose cells are at most `r /` [`DISC_CELLS`] where the grid has
    /// one; `None` when none does.
    pub fn max_beyond(&self, p: Vec2, r: f64, at: Vec2, d: Vec2) -> Option<f64> {
        if !(self.cell.x.is_finite() && self.cell.y.is_finite()) {
            return Some(self.max);
        }
        if self.misses(p, r) {
            return None;
        }
        let (lo, hi) = (p - Vec2::new(r, r), p + Vec2::new(r, r));
        let mut cell = self.cell;
        for (nx, ny, top) in &self.levels {
            if 2.0 * r > DISC_CELLS * cell.x.max(cell.y) && (*nx > 1 || *ny > 1) {
                cell = cell * 2.0;
                continue;
            }
            let (i0, i1, j0, j1) = range(self.min, cell, *nx, *ny, lo, hi);
            // Cells coarser than a quarter of the radius: the crossed ones count, or every cell
            // the half disc meets could be one, and stock all round would read as none.
            let crossed = cell.x.max(cell.y) > r * CROSSED_CELL;
            let mut best: Option<f64> = None;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let a = self.min + Vec2::new(i as f64 * cell.x, j as f64 * cell.y);
                    if !(crossed || beyond(at, d, a, a + cell))
                        || !half_disc_meets(p, r, at, d, a, a + cell)
                    {
                        continue;
                    }
                    if let Some(&c) = top.get(j * nx + i) {
                        best = Some(best.map_or(c, |b: f64| b.max(c)));
                    }
                }
            }
            return best;
        }
        Some(self.max)
    }

    fn query(&self, p: Vec2, r: f64, cells: f64, disc: bool) -> Option<f64> {
        if !(p.is_finite() && r.is_finite() && r >= 0.0) {
            return Some(self.max);
        }
        if !(self.cell.x.is_finite() && self.cell.y.is_finite()) {
            return Some(self.max);
        }
        if self.misses(p, r) {
            return None;
        }
        let (lo, hi) = (p - Vec2::new(r, r), p + Vec2::new(r, r));
        let mut cell = self.cell;
        for (nx, ny, top) in &self.levels {
            if 2.0 * r > cells * cell.x.max(cell.y) && (*nx > 1 || *ny > 1) {
                cell = cell * 2.0;
                continue;
            }
            let (i0, i1, j0, j1) = range(self.min, cell, *nx, *ny, lo, hi);
            let mut best = f64::NEG_INFINITY;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if disc {
                        let a = self.min + Vec2::new(i as f64 * cell.x, j as f64 * cell.y);
                        let b = a + cell;
                        let near = Vec2::new(p.x.clamp(a.x, b.x), p.y.clamp(a.y, b.y));
                        if (near - p).length() > r {
                            continue;
                        }
                    }
                    if let Some(&c) = top.get(j * nx + i) {
                        best = best.max(c);
                    }
                }
            }
            return Some(best);
        }
        Some(self.max)
    }
}

/// The cells (inclusive ranges) of a grid at `min` with cells of sides `cell`, `nx` × `ny`,
/// that the box from `lo` to `hi` overlaps, clamped to the grid.
fn range(
    min: Vec2,
    cell: Vec2,
    nx: usize,
    ny: usize,
    lo: Vec2,
    hi: Vec2,
) -> (usize, usize, usize, usize) {
    let idx = |v: f64, o: f64, c: f64, n: usize| {
        let k = ((v - o) / c).floor();
        if k.is_nan() || k < 0.0 {
            0
        } else {
            (k as usize).min(n.saturating_sub(1))
        }
    };
    (
        idx(lo.x, min.x, cell.x, nx),
        idx(hi.x, min.x, cell.x, nx),
        idx(lo.y, min.y, cell.y, ny),
        idx(hi.y, min.y, cell.y, ny),
    )
}

/// What stands before the operation, which the shank and the holder must clear as they must
/// the part: the bare stock box when no earlier operation cut it, else the in-process
/// material's bounds per cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Material {
    /// Material up to `top` over the rectangle from `min` to `max`.
    Box { min: Vec2, max: Vec2, top: f64 },
    /// A height no material passes, per cell.
    Grid(HeightGrid),
}

impl Material {
    /// The highest the material stands anywhere.
    pub fn max(&self) -> f64 {
        match self {
            Material::Box { top, .. } => *top,
            Material::Grid(g) => g.max,
        }
    }

    /// A cheap upper bound of the material within `r` of `p`; `None` where there is none.
    pub fn quick(&self, p: Vec2, r: f64) -> Option<f64> {
        match self {
            Material::Box { .. } => self.within(p, r),
            Material::Grid(g) => g.max_within(p, r),
        }
    }

    /// A closer upper bound of the material within `r` of `p`; `None` where there is none.
    pub fn within(&self, p: Vec2, r: f64) -> Option<f64> {
        match self {
            Material::Box { min, max, top } => {
                let near = Vec2::new(p.x.clamp(min.x, max.x), p.y.clamp(min.y, max.y));
                ((near - p).length() <= r || !p.is_finite() || !r.is_finite()).then_some(*top)
            }
            Material::Grid(g) => g.max_in_disc(p, r),
        }
    }

    /// An upper bound of the material over the part of the disc of radius `r` about `p` that
    /// lies strictly on the side `d` points to of the line through `at` across `d` (D166, a
    /// cutter beyond a part's edge, `crate::contact`); `None` where there is none. A cell (or the
    /// box) that only touches that line or the disc counts as none: it shares no area with them.
    pub fn max_beyond(&self, p: Vec2, r: f64, at: Vec2, d: Vec2) -> Option<f64> {
        if !(p.is_finite() && r.is_finite() && r >= 0.0 && at.is_finite() && d.is_finite()) {
            return Some(self.max());
        }
        match self {
            Material::Box { min, max, top } => {
                half_disc_meets(p, r, at, d, *min, *max).then_some(*top)
            }
            Material::Grid(g) => g.max_beyond(p, r, at, d),
        }
    }
}

/// The finest cell, as a share of the cutter's radius, at which [`HeightGrid::max_beyond`]
/// leaves out the cells the edge line crosses ([`beyond`]); on coarser cells it counts them.
const CROSSED_CELL: f64 = 0.25;

/// Whether the rectangle from `a` to `b` lies wholly on the side `d` points to of the line
/// through `at` across `d` (a corner on the line counts). A grid cell the line crosses is left
/// out of the material beyond it while it is fine ([`CROSSED_CELL`]): its height bounds the
/// material on both sides, and on the near side lies the material the cutter cuts at the
/// contact.
fn beyond(at: Vec2, d: Vec2, a: Vec2, b: Vec2) -> bool {
    [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)]
        .into_iter()
        .all(|q| (q - at).dot(d) >= 0.0)
}

/// Whether the rectangle from `a` to `b` shares area with the disc of radius `r` about `p` on
/// the side `d` points to of the line through `at` across `d`: the rectangle clipped to that
/// side (Sutherland–Hodgman against one line) has area and comes nearer `p` than `r`.
fn half_disc_meets(p: Vec2, r: f64, at: Vec2, d: Vec2, a: Vec2, b: Vec2) -> bool {
    let corners = [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)];
    let side = |q: Vec2| (q - at).dot(d);
    let mut poly: Vec<Vec2> = Vec::with_capacity(8);
    for i in 0..4 {
        let (u, v) = (corners[i], corners[(i + 1) % 4]);
        let (su, sv) = (side(u), side(v));
        if su >= 0.0 {
            poly.push(u);
        }
        if (su >= 0.0) != (sv >= 0.0) {
            poly.push(u + (v - u) * (su / (su - sv)));
        }
    }
    let n = poly.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some(poly.get(i)?.cross(*poly.get((i + 1) % n)?)))
        .sum();
    if area.is_nan() || area == 0.0 {
        return false;
    }
    // Inside the (convex) polygon, or nearer than `r` to one of its edges.
    let inside = (0..n).all(|i| match (poly.get(i), poly.get((i + 1) % n)) {
        (Some(&u), Some(&v)) => (v - u).cross(p - u) * area >= 0.0,
        _ => true,
    });
    inside
        || (0..n).any(|i| match (poly.get(i), poly.get((i + 1) % n)) {
            (Some(&u), Some(&v)) => {
                let e = v - u;
                let ee = e.dot(e);
                let t = if ee > 0.0 {
                    ((p - u).dot(e) / ee).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (p - (u + e * t)).length() < r
            }
            _ => false,
        })
}

/// Builds of the material's heightfield `material` tries, each on cells twice as large as the
/// last, before it takes the bare stock box.
const MATERIAL_TRIES: usize = 4;

/// What stands before the operation of `ctx`, for pieces whose narrowest radius is `radius`:
/// the bare stock box when no earlier operation cut it (or the caller gave no material), else
/// the in-process material's bounded heightfield along `axis` on cells of about a sixteenth of
/// that radius (within the rest heightfield's cell limits, coarser where the stock would need
/// more than [`crate::material::MAX_CELLS`] of them or the earlier cuts too many cell updates:
/// still bounds, only less close; the bare stock box after [`MATERIAL_TRIES`] builds).
pub fn material(
    ctx: &crate::Context,
    axis: pathcraft_geom::UnitVec3,
    radius: f64,
) -> Result<Material, crate::StrategyError> {
    let stock = ctx.stock;
    let bare = Material::Box {
        min: stock.min.xy(),
        max: stock.max.xy(),
        top: stock.max.z,
    };
    let Some(m) = ctx.material.as_deref() else {
        return Ok(bare);
    };
    if m.cuts().is_empty() {
        return Ok(bare);
    }
    let size = stock.max.xy() - stock.min.xy();
    let mut cell = (radius / 16.0).clamp(crate::rest3d::MIN_CELL, crate::rest3d::MAX_CELL);
    if !cell.is_finite() {
        cell = crate::rest3d::MAX_CELL;
    }
    for _ in 0..64 {
        let cells = (size.x / cell).ceil().max(1.0) * (size.y / cell).ceil().max(1.0);
        if cells.is_finite() && cells <= crate::material::MAX_CELLS as f64 {
            break;
        }
        cell *= 2.0;
    }
    // Too much work for the heightfield (many long earlier cuts, `material::heightfield`'s
    // bound on cell updates): coarser cells, each still a bound (a cell keeps the stock's top
    // unless a cut covers it whole), and past a few of them the bare stock box, which bounds
    // any material.
    let built = coarsened(cell, |c| {
        m.heightfield_bounded(axis, c, crate::rest3d::HEIGHT_TOL)
    })?;
    let Some(field) = built else {
        return Ok(bare);
    };
    let (nx, ny) = field.dims();
    let mut tops = Vec::with_capacity(nx.saturating_mul(ny).min(crate::material::MAX_CELLS));
    for j in 0..ny {
        for i in 0..nx {
            tops.push(field.bound(i, j).unwrap_or(stock.max.z));
        }
    }
    Ok(Material::Grid(HeightGrid::from_cells(
        field.origin(),
        field.cell_size(),
        nx,
        ny,
        &tops,
        stock.max.z,
    )))
}

/// `build` on cells of `cell`, then of twice that after each `too_large`, at most
/// [`MATERIAL_TRIES`] times: the first build that succeeds, `None` when every one was too large,
/// or the first other error.
pub fn coarsened<T>(
    cell: f64,
    mut build: impl FnMut(f64) -> Result<T, crate::StrategyError>,
) -> Result<Option<T>, crate::StrategyError> {
    let mut cell = cell;
    for _ in 0..MATERIAL_TRIES {
        match build(cell) {
            Ok(t) => return Ok(Some(t)),
            Err(e) if e.code == crate::code::TOO_LARGE => cell *= 2.0,
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}
