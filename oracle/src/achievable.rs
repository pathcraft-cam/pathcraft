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
    fn pick(self, a: f64, b: f64) -> f64 {
        match self {
            Op::Max => a.max(b),
            Op::Min => a.min(b),
        }
    }

    fn identity(self) -> f64 {
        match self {
            Op::Max => f64::NEG_INFINITY,
            Op::Min => f64::INFINITY,
        }
    }
}

/// `op` over the disc for every cell of `out`, from `src` given on window `sw` (row-major over
/// it). Cells outside `sw` take no part, so `sw` must hold every in-grid neighbour of `out`.
///
/// Per source row, the window `op` of half-width `w` grows one width at a time
/// (`H_w[i] = op(H_{w−1}[i], row[i−w], row[i+w])`), and each row offset `dj` whose span has that
/// width folds it into output row `j − dj`.
pub fn disc_filter(src: &[f64], sw: Window, out: Window, d: &[(i64, i64)], op: Op) -> Vec<f64> {
    let (ow, oh) = (out.width(), out.height());
    let mut res = vec![op.identity(); ow.saturating_mul(oh)];
    let n = sw.width();
    // Output columns as positions in the source rows (out lies within sw).
    if ow == 0 || oh == 0 || n == 0 || out.i0 < sw.i0 || out.i1 > sw.i1 {
        return res;
    }
    let (lo, hi) = (out.i0 - sw.i0, out.i1 - sw.i0);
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
    let pick = |a: &mut [f64], b: &[f64]| {
        for (x, &y) in a.iter_mut().zip(b) {
            *x = op.pick(*x, y);
        }
    };
    let mut h = vec![0.0; ow];
    for sj in 0..sw.height() {
        let a0 = sj.saturating_mul(n);
        let Some(row) = src.get(a0..a0.saturating_add(n)) else {
            continue;
        };
        let Some(init) = row.get(lo..hi) else {
            continue;
        };
        h.copy_from_slice(init);
        let j = (sw.j0 + sj) as i64;
        for (w, djs) in by_width.iter().enumerate() {
            if w > 0 {
                // Left neighbours row[i − w], for output positions i ≥ w.
                let s = lo.max(w);
                if s < hi
                    && let (Some(dst), Some(left)) = (h.get_mut(s - lo..), row.get(s - w..hi - w))
                {
                    pick(dst, left);
                }
                // Right neighbours row[i + w], for i + w < n.
                let e = hi.min(n.saturating_sub(w));
                if lo < e
                    && let (Some(dst), Some(right)) = (h.get_mut(..e - lo), row.get(lo + w..e + w))
                {
                    pick(dst, right);
                }
            }
            for &dj in djs {
                let oj = j - dj;
                if oj < out.j0 as i64 || oj >= out.j1 as i64 {
                    continue;
                }
                let o0 = (oj as usize - out.j0) * ow;
                if let Some(dst) = res.get_mut(o0..o0 + ow) {
                    pick(dst, &h);
                }
            }
        }
    }
    res
}

/// The flat-cutter closing of `target` (row-major over an `nx × ny` grid) on window `win`:
/// `ach` per cell of `win`, row-major over it.
pub fn closing_flat(
    target: &dyn Fn(usize, usize) -> f64,
    nx: usize,
    ny: usize,
    cell: f64,
    radius: f64,
    win: Window,
) -> Vec<f64> {
    let d = disc(radius, cell);
    let dd = disc(radius + half_diagonal(cell), cell);
    let drop_win = win.grown(reach(&d), nx, ny);
    let src_win = drop_win.grown(reach(&dd), nx, ny);
    let mut src = Vec::with_capacity(src_win.cells());
    for j in src_win.j0..src_win.j1 {
        for i in src_win.i0..src_win.i1 {
            src.push(target(i, j));
        }
    }
    let drop = disc_filter(&src, src_win, drop_win, &dd, Op::Max);
    disc_filter(&drop, drop_win, win, &d, Op::Min)
}

/// Half the cell diagonal (see the module note).
pub fn half_diagonal(cell: f64) -> f64 {
    cell * (0.5f64).sqrt()
}

/// The reference: `ach` at cell `(i, j)` by plain loops over the disc (oracle.md §3, "Cost of
/// the achievable surface"; kept for the tests).
pub fn closing_brute(
    target: &dyn Fn(usize, usize) -> f64,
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
