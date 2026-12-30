//! The achievable surface (docs/oracle.md §2 step 4): the lowest surface a 3-axis cutter can
//! leave over a target height field, so that the oracle tells "the tool cannot reach there" from
//! "the strategy missed it" without trusting the strategy's warnings.
//!
//! For a flat cutter of radius `R`, with `D_ρ(p)` the cell centres within `ρ` of cell centre `p`:
//! `drop[p] = max_{q∈D_{R+h}(p)} target[q]` (the lowest tip height at `p` that stays out of the
//! target) and `ach[q] = min_{p∈D_R(q)} drop[p]` (the lowest the cutter's bottom gets at `q`): a
//! dilation followed by an erosion with flat discs, the morphological closing of the target. The
//! minimum over the program's tools is the achievable surface. Cells outside the grid take no
//! part in either step; the grid already extends a tool radius beyond the stock.
//!
//! `h` is half the cell diagonal, `cell·√2/2`. A cell's height stands for the part over the
//! whole cell, and a cutter can touch that square while its disc holds no cell centre of it:
//! with `h = 0` a tool placed there would cut the part between centres, and the cells it seems
//! to reach along every wall and in every corner would read as the strategy's misses. With `h`,
//! every cell whose square the cutter could touch holds it back, so the achievable surface errs
//! towards "cannot reach" by at most `h` along walls (the order of the leftover check's blind
//! spot, oracle.md §2 step 3; the report states it), never towards demanding material the tool
//! cannot remove.
//!
//! [`closing_brute`] evaluates these terms by plain loops over the disc and is the reference.
//! [`closing_flat`] evaluates the same terms faster and agrees with it bit for bit, because
//! maxima and minima are exact in floating point whatever the order: the disc is the union of
//! one span per row offset, so a disc maximum is the maximum over rows of a 1-D window maximum,
//! and one row's window maxima for every span width follow from one another, one width at a
//! time.
//!
//! Source: grey-scale dilation, erosion and closing by a flat structuring element, J. Serra,
//! "Image Analysis and Mathematical Morphology" (1982), ch. XII, applied to the cutter's reach as
//! oracle.md §2 step 4 defines it; a flat structuring element as the union of its row
//! segments.

use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;

/// Cells asked of [`closing_profile`] between two cancellation checkpoints.
const CELLS_PER_CHECK: usize = 256;

/// A rectangle of cells, half-open: columns `i0..i1`, rows `j0..j1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub i0: usize,
    pub i1: usize,
    pub j0: usize,
    pub j1: usize,
}

impl Window {
    pub fn width(&self) -> usize {
        self.i1.saturating_sub(self.i0)
    }

    pub fn height(&self) -> usize {
        self.j1.saturating_sub(self.j0)
    }

    pub fn cells(&self) -> usize {
        self.width().saturating_mul(self.height())
    }

    /// Grown by `k` cells on every side, clipped to an `nx × ny` grid.
    pub fn grown(&self, k: usize, nx: usize, ny: usize) -> Window {
        Window {
            i0: self.i0.saturating_sub(k),
            i1: self.i1.saturating_add(k).min(nx),
            j0: self.j0.saturating_sub(k),
            j1: self.j1.saturating_add(k).min(ny),
        }
    }

    fn contains(&self, i: usize, j: usize) -> bool {
        (self.i0..self.i1).contains(&i) && (self.j0..self.j1).contains(&j)
    }
}

/// The cell offsets `(di, dj)` with `(di·cell)² + (dj·cell)² ≤ radius²`, as one span
/// `-w..=w` per row offset `dj`: `(dj, w)`. Membership uses exactly this expression everywhere.
pub fn disc(radius: f64, cell: f64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    if !(radius.is_finite() && radius >= 0.0 && cell.is_finite() && cell > 0.0) {
        return out;
    }
    let inside = |di: i64, dj: i64| {
        let (dx, dy) = (di as f64 * cell, dj as f64 * cell);
        dx * dx + dy * dy <= radius * radius
    };
    let k = (radius / cell).floor() as i64 + 1;
    for dj in -k..=k {
        if !inside(0, dj) {
            continue;
        }
        let mut w = 0;
        while w < k && inside(w + 1, dj) {
            w += 1;
        }
        out.push((dj, w));
    }
    out
}

/// How close (relative) `radius / cell` must be to a whole number for [`allowance_disc`] to
/// decide membership in whole cells (owner decision D84).
pub const WHOLE_CELLS_REL_EPS: f64 = 1e-9;

/// The disc of the comparison's allowance dilation (oracle.md §2 step 4, D84): when
/// `radius / cell` is within [`WHOLE_CELLS_REL_EPS`] (relative) of a whole number `k`, the
/// offsets with `di² + dj² ≤ k²`, decided in whole cells, so a cell exactly `radius` away
/// belongs to it (in floating point `6 · 0.05` exceeds `0.3`, and [`disc`] leaves it out);
/// otherwise exactly [`disc`]. Spans as [`disc`] gives them.
pub fn allowance_disc(radius: f64, cell: f64) -> Vec<(i64, i64)> {
    if !(radius.is_finite() && radius >= 0.0 && cell.is_finite() && cell > 0.0) {
        return Vec::new();
    }
    let q = radius / cell;
    let k = q.round();
    if !(q.is_finite() && (q - k).abs() <= WHOLE_CELLS_REL_EPS * q && k < 1e6) {
        return disc(radius, cell);
    }
    let k = k as i64;
    let k2 = k.saturating_mul(k);
    let mut out = Vec::new();
    for dj in -k..=k {
        let rest = k2.saturating_sub(dj.saturating_mul(dj));
        let mut w = 0i64;
        while (w + 1).saturating_mul(w + 1) <= rest {
            w += 1;
        }
        out.push((dj, w));
    }
    out
}

/// The disc's reach in cells (largest `|dj|` or `w`).
pub fn reach(d: &[(i64, i64)]) -> usize {
    d.iter()
        .map(|&(dj, w)| dj.unsigned_abs().max(w.unsigned_abs()))
        .max()
        .unwrap_or(0) as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Max,
    Min,
}

impl Op {
    fn identity(self) -> f64 {
        match self {
            Op::Max => f64::NEG_INFINITY,
            Op::Min => f64::INFINITY,
        }
    }
}

fn pick_into(op: Op, a: &mut [f64], b: &[f64]) {
    match op {
        Op::Max => {
            for (x, &y) in a.iter_mut().zip(b) {
                *x = x.max(y);
            }
        }
        Op::Min => {
            for (x, &y) in a.iter_mut().zip(b) {
                *x = x.min(y);
            }
        }
    }
}

/// One source row (`row`, grid row `j`) of [`disc_filter`] into the output columns `lo..hi`
/// (positions in the row): `h` is the row buffer and `res` the result of these columns,
/// row-major over the output rows `out.j0..out.j1`, both `hi − lo` wide.
#[allow(clippy::too_many_arguments)]
fn fold_row(
    op: Op,
    row: &[f64],
    (lo, hi): (usize, usize),
    j: i64,
    by_width: &[Vec<i64>],
    out: Window,
    h: &mut [f64],
    res: &mut [f64],
) {
    let n = row.len();
    let bw = hi - lo;
    let Some(init) = row.get(lo..hi) else {
        return;
    };
    if h.len() != bw {
        return;
    }
    h.copy_from_slice(init);
    for (w, djs) in by_width.iter().enumerate() {
        if w > 0 {
            // Left neighbours row[i − w], for output positions i ≥ w.
            let s = lo.max(w);
            if s < hi
                && let (Some(dst), Some(left)) = (h.get_mut(s - lo..), row.get(s - w..hi - w))
            {
                pick_into(op, dst, left);
            }
            // Right neighbours row[i + w], for i + w < n.
            let e = hi.min(n.saturating_sub(w));
            if lo < e
                && let (Some(dst), Some(right)) = (h.get_mut(..e - lo), row.get(lo + w..e + w))
            {
                pick_into(op, dst, right);
            }
        }
        for &dj in djs {
            let oj = j - dj;
            if oj < out.j0 as i64 || oj >= out.j1 as i64 {
                continue;
            }
            let o0 = (oj as usize - out.j0) * bw;
            if let Some(dst) = res.get_mut(o0..o0 + bw) {
                pick_into(op, dst, h);
            }
        }
    }
}

/// Source rows one [`disc_filter`] hands to its column bands between two runs of checkpoints.
const ROWS_PER_HANDOVER: usize = 16;

/// The narrowest column band of [`disc_filter`]: narrower, a band's short slices cost more than
/// its thread saves.
const MIN_BAND_COLUMNS: usize = 128;

/// `op` over the disc for every cell of `out`, from `src` given on window `sw` (row-major over
/// it). Cells outside `sw` take no part, so `sw` must hold every in-grid neighbour of `out`.
///
/// Per source row, the window `op` of half-width `w` grows one width at a time
/// (`H_w[i] = op(H_{w−1}[i], row[i−w], row[i+w])`), and each row offset `dj` whose span has that
/// width folds it into output row `j − dj`. It checks `cancel` once per source row.
///
/// The output columns are split into one band per thread ([`crate::par`]). A band reads the
/// source rows and writes its own columns only, and every output cell takes the same operands
/// in the same order whatever the number of bands, so the result is the same bit for bit. The
/// source rows go to the bands a few at a time, and the calling thread passes their checkpoints
/// in between.
pub fn disc_filter(
    src: &[f64],
    sw: Window,
    out: Window,
    d: &[(i64, i64)],
    op: Op,
    cancel: &Cancel,
) -> Result<Vec<f64>, Cancelled> {
    let (ow, oh) = (out.width(), out.height());
    let mut res = vec![op.identity(); ow.saturating_mul(oh)];
    let n = sw.width();
    // Output columns as positions in the source rows (out lies within sw).
    if ow == 0 || oh == 0 || n == 0 || out.i0 < sw.i0 || out.i1 > sw.i1 {
        return Ok(res);
    }
    let lo = out.i0 - sw.i0;
    let max_w = d
        .iter()
        .map(|&(_, w)| w.unsigned_abs() as usize)
        .max()
        .unwrap_or(0);
    // Row offsets by span width.
    let mut by_width: Vec<Vec<i64>> = vec![Vec::new(); max_w + 1];
    for &(dj, w) in d {
        if let Some(v) = by_width.get_mut(w.unsigned_abs() as usize) {
            v.push(dj);
        }
    }
    /// One band: the output columns `lo..hi` (positions in the source rows), its part of the
    /// result (row-major, `hi − lo` wide) and its row buffer.
    struct Band {
        lo: usize,
        hi: usize,
        res: Vec<f64>,
        h: Vec<f64>,
    }
    // One band per thread (one thread: the plain loop over whole rows).
    let count = (ow / MIN_BAND_COLUMNS).clamp(1, crate::par::threads());
    let mut bands: Vec<Band> = (0..count)
        .map(|b| {
            let (b_lo, b_hi) = (lo + b * ow / count, lo + (b + 1) * ow / count);
            Band {
                lo: b_lo,
                hi: b_hi,
                res: vec![op.identity(); (b_hi - b_lo).saturating_mul(oh)],
                h: vec![0.0; b_hi - b_lo],
            }
        })
        .collect();
    let row_into = |band: &mut Band, sj: usize| {
        let a0 = sj.saturating_mul(n);
        if let Some(row) = src.get(a0..a0.saturating_add(n)) {
            let j = (sw.j0 + sj) as i64;
            let cols = (band.lo, band.hi);
            fold_row(op, row, cols, j, &by_width, out, &mut band.h, &mut band.res);
        }
    };
    let mut sj0 = 0usize;
    while sj0 < sw.height() {
        let sj1 = (sj0 + ROWS_PER_HANDOVER).min(sw.height());
        // The checkpoints of these rows, then the rows.
        for _ in sj0..sj1 {
            cancel.check()?;
        }
        crate::par::for_each_mut(&mut bands, |_, band| {
            for sj in sj0..sj1 {
                row_into(band, sj);
            }
        });
        sj0 = sj1;
    }
    for band in &bands {
        let bw = band.hi - band.lo;
        if bw == 0 {
            continue;
        }
        let c0 = band.lo - lo;
        for (oj, part) in band.res.chunks_exact(bw).enumerate() {
            let o0 = oj * ow + c0;
            if let Some(dst) = res.get_mut(o0..o0 + bw) {
                dst.copy_from_slice(part);
            }
        }
    }
    Ok(res)
}

/// `target` at every cell of `win`, row-major over it; the rows are evaluated a few at a time on
/// several cores ([`crate::par`]), with one checkpoint per row passed by the calling thread.
fn window_values(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    win: Window,
    cancel: &Cancel,
) -> Result<Vec<f64>, Cancelled> {
    let mut out = Vec::with_capacity(win.cells());
    let mut j0 = win.j0;
    while j0 < win.j1 {
        let j1 = (j0 + ROWS_PER_HANDOVER).min(win.j1);
        for _ in j0..j1 {
            cancel.check()?;
        }
        let rows = crate::par::map(j1 - j0, 1, |r| {
            (win.i0..win.i1)
                .map(|i| target(i, j0 + r))
                .collect::<Vec<f64>>()
        });
        for row in rows {
            out.extend(row);
        }
        j0 = j1;
    }
    Ok(out)
}

/// The flat-cutter closing of `target` (row-major over an `nx × ny` grid) on window `win`:
/// `ach` per cell of `win`, row-major over it.
pub fn closing_flat(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    radius: f64,
    win: Window,
) -> Vec<f64> {
    // A token never set never stops it.
    closing_flat_cancellable(target, nx, ny, cell, radius, win, &Cancel::never())
        .unwrap_or_default()
}

/// [`closing_flat`] that checks `cancel` once per row it filters: `Err(Cancelled)` once it is
/// set, else exactly [`closing_flat`]'s result.
pub fn closing_flat_cancellable(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    radius: f64,
    win: Window,
    cancel: &Cancel,
) -> Result<Vec<f64>, Cancelled> {
    closing_flat_radii(
        target,
        nx,
        ny,
        cell,
        radius + half_diagonal(cell),
        radius,
        win,
        cancel,
    )
}

/// The flat closing with its two radii given: the dilation over `D_dilate`, then the erosion
/// over `D_erode` ([`closing_flat_cancellable`] is `dilate = R + h`, `erode = R`). With
/// `dilate = R − h` and `erode = R + h` it is the reach of a cutter shrunk by `h` placed
/// anywhere within `h` of a cell centre, which no placement of the cutter itself exceeds
/// (the candidates of [`crate::reach`]).
#[allow(clippy::too_many_arguments)]
pub fn closing_flat_radii(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    dilate: f64,
    erode: f64,
    win: Window,
    cancel: &Cancel,
) -> Result<Vec<f64>, Cancelled> {
    let d = disc(erode, cell);
    let dd = disc(dilate, cell);
    let drop_win = win.grown(reach(&d), nx, ny);
    let src_win = drop_win.grown(reach(&dd), nx, ny);
    let src = window_values(target, src_win, cancel)?;
    let drop = disc_filter(&src, src_win, drop_win, &dd, Op::Max, cancel)?;
    disc_filter(&drop, drop_win, win, &d, Op::Min, cancel)
}

/// Half the cell diagonal (see the module note).
pub fn half_diagonal(cell: f64) -> f64 {
    cell * (0.5f64).sqrt()
}

/// The reference: `ach` at cell `(i, j)` by plain loops over the disc (oracle.md §3, "Cost of
/// the achievable surface"; kept for the tests).
pub fn closing_brute(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    radius: f64,
    i: usize,
    j: usize,
) -> f64 {
    let d = disc(radius, cell);
    let dd = disc(radius + half_diagonal(cell), cell);
    let grid = Window {
        i0: 0,
        i1: nx,
        j0: 0,
        j1: ny,
    };
    let neighbours = |i: usize, j: usize, d: &[(i64, i64)]| {
        let mut v = Vec::new();
        for &(dj, w) in d {
            for di in -w..=w {
                let (ii, jj) = (i as i64 + di, j as i64 + dj);
                if ii >= 0 && jj >= 0 && grid.contains(ii as usize, jj as usize) {
                    v.push((ii as usize, jj as usize));
                }
            }
        }
        v
    };
    let mut ach = f64::INFINITY;
    for (pi, pj) in neighbours(i, j, &d) {
        let mut drop = f64::NEG_INFINITY;
        for (qi, qj) in neighbours(pi, pj, &dd) {
            drop = drop.max(target(qi, qj));
        }
        ach = ach.min(drop);
    }
    ach
}

/// Work cap of [`closing_profile`] (offset evaluations over all its cells of one comparison):
/// the owner's value (D72; oracle.md §3, "Cost of the achievable surface"). Past it, the
/// remaining cells get no achievable height and are judged against the target alone, which
/// never excuses leftover.
pub const PROFILE_WORK_CAP: u64 = 20_000_000_000;

/// Offsets within `radius` (the [`disc`] membership), nearest first: `(di, dj, ρ)`.
fn offsets_by_distance(radius: f64, cell: f64) -> Vec<(i64, i64, f64)> {
    let mut out = Vec::new();
    for (dj, w) in disc(radius, cell) {
        for di in -w..=w {
            out.push((di, dj, di * di + dj * dj));
        }
    }
    out.sort_by_key(|&(di, dj, k)| (k, dj, di));
    out.into_iter()
        .map(|(di, dj, k)| (di, dj, cell * (k as f64).sqrt()))
        .collect()
}

/// The closing for a cutter with a non-flat profile (ball, bull-nose) at the given cells:
/// `drop[p] = max_{q∈D_{R+h}(p)} target[q] − profile(max(0, |q−p| − h))` (the lowest tip height
/// at `p` that stays out of the target; a cell's height stands for its whole square, so the
/// cutter is taken to reach it `h` sooner) and `ach[q] = min_{p∈D_R(q)} drop[p] +
/// profile(|q−p|)`. With a flat profile these are [`closing_brute`]'s terms.
///
/// Exact by branch and bound: the offsets run nearest first, and a maximum (minimum) stops once
/// the flat dilation (erosion) of the target over the rest, less (plus) the profile at the next
/// distance, cannot beat it. Every term it skips is no better in floating point either (the
/// rounding of `a − b` and `a + b` is monotone), so the result is bit for bit the brute force's
/// ([`closing_profile_brute`], in the tests). `drop` is kept per cell and shared. A cell left
/// when `work` runs out gets `None`.
pub fn closing_profile(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    shape: &crate::profile::CutterShape,
    cells: &[(usize, usize)],
    work: &mut u64,
) -> Vec<Option<f64>> {
    // A token never set never stops it.
    closing_profile_cancellable(target, nx, ny, cell, shape, cells, work, &Cancel::never())
        .unwrap_or_default()
}

/// [`closing_profile`] that checks `cancel` once per row it filters and every few hundred
/// cells it is asked for: `Err(Cancelled)` once it is set, else exactly [`closing_profile`]'s
/// result.
#[allow(clippy::too_many_arguments)]
pub fn closing_profile_cancellable(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    shape: &crate::profile::CutterShape,
    cells: &[(usize, usize)],
    work: &mut u64,
    cancel: &Cancel,
) -> Result<Vec<Option<f64>>, Cancelled> {
    let r = shape.radius();
    let h = half_diagonal(cell);
    let prof = |rho: f64| crate::profile::height(shape, rho.clamp(0.0, r)).unwrap_or(0.0);
    let ach_off = offsets_by_distance(r, cell);
    let drop_off = offsets_by_distance(r + h, cell);
    let ach_prof: Vec<f64> = ach_off.iter().map(|&(_, _, rho)| prof(rho)).collect();
    let drop_prof: Vec<f64> = drop_off.iter().map(|&(_, _, rho)| prof(rho - h)).collect();
    let (Some(i0), Some(i1), Some(j0), Some(j1)) = (
        cells.iter().map(|c| c.0).min(),
        cells.iter().map(|c| c.0).max(),
        cells.iter().map(|c| c.1).min(),
        cells.iter().map(|c| c.1).max(),
    ) else {
        return Ok(Vec::new());
    };
    let win = Window {
        i0,
        i1: i1 + 1,
        j0,
        j1: j1 + 1,
    };
    let d_r = disc(r, cell);
    let d_rh = disc(r + h, cell);
    let drop_win = win.grown(reach(&d_r), nx, ny);
    let src_win = drop_win.grown(reach(&d_rh), nx, ny);
    let src = window_values(target, src_win, cancel)?;
    // Bounds: the flat dilation of the target over D_{R+h} at every drop cell, and the flat
    // erosion of the target over D_R at every asked cell (drop[p] ≥ target[p]).
    let dil = disc_filter(&src, src_win, drop_win, &d_rh, Op::Max, cancel)?;
    let tgt_drop: Vec<f64> = (drop_win.j0..drop_win.j1)
        .flat_map(|j| (drop_win.i0..drop_win.i1).map(move |i| (i, j)))
        .map(|(i, j)| target(i, j))
        .collect();
    cancel.check()?;
    let ero = disc_filter(&tgt_drop, drop_win, win, &d_r, Op::Min, cancel)?;
    let at = |w: &Window, i: i64, j: i64| -> Option<usize> {
        (i >= w.i0 as i64 && i < w.i1 as i64 && j >= w.j0 as i64 && j < w.j1 as i64)
            .then(|| (j as usize - w.j0) * w.width() + (i as usize - w.i0))
    };
    // drop[p] by branch and bound over D_{R+h}(p), and the offsets it evaluated (its work). A
    // pure function of p; never NaN (a maximum from −∞ that ignores NaN operands).
    let drop_at = |dk: usize, pi: i64, pj: i64| -> (f64, u64) {
        let upper = dil.get(dk).copied().unwrap_or(f64::INFINITY);
        let mut m = f64::NEG_INFINITY;
        let mut evaluated = 0u64;
        for (l, &(qi, qj, _)) in drop_off.iter().enumerate() {
            let ql = drop_prof.get(l).copied().unwrap_or(0.0);
            if upper - ql <= m {
                break;
            }
            evaluated += 1;
            let (qi, qj) = (pi + qi, pj + qj);
            if qi < 0 || qj < 0 || qi >= nx as i64 || qj >= ny as i64 {
                continue;
            }
            // The target at q, from the window read above (the same value).
            let tq = at(&src_win, qi, qj)
                .and_then(|k| src.get(k).copied())
                .unwrap_or_else(|| target(qi as usize, qj as usize));
            m = m.max(tq - ql);
        }
        (m, evaluated)
    };
    // The drop cells of one asked cell, nearest first, as far as its bound lets them matter:
    // `visit(k, dk, pi, pj)` returns drop[p] + profile, or `None` to stop.
    let walk = |ci: usize, cj: usize, visit: &mut dyn FnMut(usize, i64, i64) -> Option<f64>| {
        let wk = at(&win, ci as i64, cj as i64)?;
        let lower = ero.get(wk).copied().unwrap_or(f64::NEG_INFINITY);
        let mut best = f64::INFINITY;
        for (k, &(di, dj, _)) in ach_off.iter().enumerate() {
            let pk = ach_prof.get(k).copied().unwrap_or(0.0);
            if lower + pk >= best {
                break;
            }
            let (pi, pj) = (ci as i64 + di, cj as i64 + dj);
            if pi < 0 || pj < 0 || pi >= nx as i64 || pj >= ny as i64 {
                continue;
            }
            let Some(dk) = at(&drop_win, pi, pj) else {
                continue;
            };
            best = best.min(visit(dk, pi, pj)? + pk);
        }
        Some(best)
    };
    let mut out = Vec::with_capacity(cells.len());
    if crate::par::threads() == 1 {
        // One thread: drop[p] is kept as it is first needed, and the work is counted as it is
        // done.
        let mut drop_memo: Vec<f64> = vec![f64::NAN; drop_win.cells()];
        for (n, &(ci, cj)) in cells.iter().enumerate() {
            if n % CELLS_PER_CHECK == 0 {
                cancel.check()?;
            }
            if *work == 0 {
                out.push(None);
                continue;
            }
            let got = walk(ci, cj, &mut |dk, pi, pj| {
                let mut d = drop_memo.get(dk).copied().unwrap_or(f64::NAN);
                if d.is_nan() {
                    let (m, evaluated) = drop_at(dk, pi, pj);
                    *work = work.saturating_sub(evaluated);
                    if *work == 0 {
                        return None;
                    }
                    d = m;
                    if let Some(slot) = drop_memo.get_mut(dk) {
                        *slot = d;
                    }
                }
                *work = work.saturating_sub(1);
                Some(d)
            });
            out.push(got);
        }
        return Ok(out);
    }
    // Several threads. drop[p] and its work are pure functions of p, and the drop cells a cell
    // visits are a pure function of the cell, so the cells between two checkpoints are walked
    // together ([`crate::par`]) on a shared table of drop values (a value written twice is the
    // same value), each returning its height and the drop cells it visited in order. The work
    // is then counted on the calling thread in cell order, as the one-thread loop counts it: a
    // drop cell costs its work where it is first visited, and a cell reached with no work left
    // gets no height. Cells walked past the end of the work are thrown away.
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering;
    const UNSET: u64 = u64::MAX;
    let table: Vec<(AtomicU64, AtomicU64)> = (0..drop_win.cells())
        .map(|_| (AtomicU64::new(UNSET), AtomicU64::new(0)))
        .collect();
    let walk_shared = |n: usize| -> (Option<f64>, Vec<usize>) {
        let mut visited = Vec::new();
        let Some(&(ci, cj)) = cells.get(n) else {
            return (None, visited);
        };
        let got = walk(ci, cj, &mut |dk, pi, pj| {
            let slot = table.get(dk)?;
            // The work is stored before the value, so a set value has its work.
            let bits = slot.0.load(Ordering::Acquire);
            let d = if bits == UNSET {
                let (m, evaluated) = drop_at(dk, pi, pj);
                slot.1.store(evaluated, Ordering::Release);
                slot.0.store(m.to_bits(), Ordering::Release);
                m
            } else {
                f64::from_bits(bits)
            };
            visited.push(dk);
            Some(d)
        });
        (got, visited)
    };
    let mut charged = vec![false; drop_win.cells()];
    let mut n0 = 0usize;
    while n0 < cells.len() {
        // The checkpoint of cell n0 (a multiple of CELLS_PER_CHECK), then the cells up to the
        // next one.
        cancel.check()?;
        let n1 = (n0 + CELLS_PER_CHECK).min(cells.len());
        if *work == 0 {
            out.extend((n0..n1).map(|_| None));
            n0 = n1;
            continue;
        }
        let walked = crate::par::map(n1 - n0, 1, |i| walk_shared(n0 + i));
        for (got, visited) in walked {
            if *work == 0 {
                out.push(None);
                continue;
            }
            let mut ok = true;
            for dk in visited {
                if let Some(c) = charged.get_mut(dk)
                    && !*c
                {
                    let evaluated = table.get(dk).map_or(0, |s| s.1.load(Ordering::Acquire));
                    *work = work.saturating_sub(evaluated);
                    if *work == 0 {
                        ok = false;
                        break;
                    }
                    *c = true;
                }
                *work = work.saturating_sub(1);
            }
            out.push(if ok { got } else { None });
        }
        n0 = n1;
    }
    Ok(out)
}

/// The reference for [`closing_profile`]: the same terms by plain loops (tests only; slow).
pub fn closing_profile_brute(
    target: &(dyn Fn(usize, usize) -> f64 + Sync),
    nx: usize,
    ny: usize,
    cell: f64,
    shape: &crate::profile::CutterShape,
    i: usize,
    j: usize,
) -> f64 {
    let r = shape.radius();
    let h = half_diagonal(cell);
    let prof = |rho: f64| crate::profile::height(shape, rho.clamp(0.0, r)).unwrap_or(0.0);
    let inside = |x: i64, y: i64| x >= 0 && y >= 0 && x < nx as i64 && y < ny as i64;
    let mut ach = f64::INFINITY;
    for (di, dj, rho) in offsets_by_distance(r, cell) {
        let (pi, pj) = (i as i64 + di, j as i64 + dj);
        if !inside(pi, pj) {
            continue;
        }
        let mut drop = f64::NEG_INFINITY;
        for (qi, qj, rq) in offsets_by_distance(r + h, cell) {
            let (qi, qj) = (pi + qi, pj + qj);
            if inside(qi, qj) {
                drop = drop.max(target(qi as usize, qj as usize) - prof(rq - h));
            }
        }
        ach = ach.min(drop + prof(rho));
    }
    ach
}
