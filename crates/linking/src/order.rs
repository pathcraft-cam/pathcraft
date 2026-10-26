//! Ordering groups of chains to shorten the rapids between them.
//!
//! Source: the nearest-neighbour construction and the 2-opt improvement for the travelling
//! salesman problem: D. J. Rosenkrantz, R. E. Stearns, P. M. Lewis, "An analysis of several
//! heuristics for the traveling salesman problem", SIAM J. Comput. 6 (1977) 563–581 (nearest
//! neighbour); G. A. Croes, "A method for solving traveling-salesman problems", Operations
//! Research 6 (1958) 791–812 (2-opt). Here the path is open and starts at a fixed point (the
//! tool's position). Nearest neighbour searches a bucket grid ring by ring, so it is not
//! quadratic; ties go to the lower index, so the order is deterministic.

use pathcraft_geom::Vec2;

/// 2-opt runs only up to this many groups (its passes are quadratic); above it the nearest-
/// neighbour order stands.
pub const TWO_OPT_MAX: usize = 3000;
/// At most this many improving 2-opt passes.
const TWO_OPT_PASSES: usize = 50;

/// A bucket grid over points for nearest-neighbour queries with removal.
struct Buckets {
    min: Vec2,
    cell: f64,
    nx: i64,
    ny: i64,
    cells: Vec<Vec<usize>>,
}

impl Buckets {
    fn new(points: &[Vec2]) -> Self {
        let (mut min, mut max) = (Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN));
        for p in points {
            min = min.min(*p);
            max = max.max(*p);
        }
        if points.is_empty() {
            min = Vec2::ZERO;
            max = Vec2::ZERO;
        }
        let size = max - min;
        let n = points.len().max(1) as f64;
        // About one point per cell.
        let cell = (size.x.max(size.y) / n.sqrt()).max(1e-6);
        let nx = ((size.x / cell).floor() as i64 + 1).clamp(1, 1 << 15);
        let ny = ((size.y / cell).floor() as i64 + 1).clamp(1, 1 << 15);
        let cell = cell.max(size.x / nx as f64).max(size.y / ny as f64);
        let mut b = Buckets {
            min,
            cell,
            nx,
            ny,
            cells: vec![Vec::new(); (nx * ny) as usize],
        };
        for (i, p) in points.iter().enumerate() {
            let k = b.key(*p);
            if let Some(c) = b.cells.get_mut(k) {
                c.push(i);
            }
        }
        b
    }

    fn coords(&self, p: Vec2) -> (i64, i64) {
        let x = ((p.x - self.min.x) / self.cell).floor() as i64;
        let y = ((p.y - self.min.y) / self.cell).floor() as i64;
        (x.clamp(0, self.nx - 1), y.clamp(0, self.ny - 1))
    }

    fn key(&self, p: Vec2) -> usize {
        let (x, y) = self.coords(p);
        (y * self.nx + x) as usize
    }

    /// The nearest unused point to `q` (lowest index among equals), marking it used.
    fn take_nearest(&mut self, q: Vec2, points: &[Vec2], used: &mut [bool]) -> Option<usize> {
        let (cx, cy) = self.coords(q);
        // Distance from q to its cell's border bounds what ring k can hold.
        let mut best: Option<(f64, usize)> = None;
        let max_ring = self.nx.max(self.ny);
        for k in 0..=max_ring {
            for x in cx - k..=cx + k {
                for y in cy - k..=cy + k {
                    if (x - cx).abs() != k && (y - cy).abs() != k {
                        continue; // inside the ring, already scanned
                    }
                    if x < 0 || y < 0 || x >= self.nx || y >= self.ny {
                        continue;
                    }
                    let Some(cell) = self.cells.get((y * self.nx + x) as usize) else {
                        continue;
                    };
                    for &i in cell {
                        if used.get(i).copied().unwrap_or(true) {
                            continue;
                        }
                        let Some(p) = points.get(i) else { continue };
                        let d = (*p - q).length();
                        let better = match best {
                            None => true,
                            Some((bd, bi)) => d < bd || (d == bd && i < bi),
                        };
                        if better {
                            best = Some((d, i));
                        }
                    }
                }
            }
            // Every point in ring k+1 or beyond is at least k·cell away (q lies in ring 0's
            // cell, or is clamped to the border, which only moves it further).
            if let Some((bd, _)) = best
                && bd < k as f64 * self.cell
            {
                break;
            }
        }
        let (_, i) = best?;
        if let Some(u) = used.get_mut(i) {
            *u = true;
        }
        // Drop it from its bucket so later scans stay short.
        let key = points.get(i).map(|p| self.key(*p));
        if let Some(c) = key.and_then(|k| self.cells.get_mut(k)) {
            c.retain(|&j| j != i);
        }
        Some(i)
    }
}

/// The order in which to visit groups that are entered at `entries[i]` and left at `exits[i]`,
/// starting from `start`: nearest entry from the current exit each time, then 2-opt when every
/// group is entered and left at the same point (so a reversed stretch costs the same) and there
/// are at most [`TWO_OPT_MAX`] groups.
pub fn order(start: Vec2, entries: &[Vec2], exits: &[Vec2]) -> Vec<usize> {
    let n = entries.len();
    let mut buckets = Buckets::new(entries);
    let mut used = vec![false; n];
    let mut tour = Vec::with_capacity(n);
    let mut at = start;
    while let Some(i) = buckets.take_nearest(at, entries, &mut used) {
        tour.push(i);
        at = exits.get(i).copied().unwrap_or(at);
    }
    let symmetric = entries
        .iter()
        .zip(exits)
        .all(|(a, b)| (*a - *b).length() <= 1e-9);
    if symmetric && n <= TWO_OPT_MAX {
        two_opt(start, entries, &mut tour);
    }
    tour
}

/// Length of the open path from `start` through `points` in `tour` order.
pub fn path_length(start: Vec2, points: &[Vec2], tour: &[usize]) -> f64 {
    let mut at = start;
    let mut len = 0.0;
    for &i in tour {
        if let Some(p) = points.get(i) {
            len += (*p - at).length();
            at = *p;
        }
    }
    len
}

/// 2-opt on the open path start → tour: reverse a stretch whenever that shortens the path.
fn two_opt(start: Vec2, points: &[Vec2], tour: &mut [usize]) {
    let n = tour.len();
    // pos(k): 0 is the start, k ≥ 1 is tour[k − 1].
    let pos = |tour: &[usize], k: usize| -> Vec2 {
        if k == 0 {
            start
        } else {
            tour.get(k - 1)
                .and_then(|&i| points.get(i))
                .copied()
                .unwrap_or(start)
        }
    };
    let d = |a: Vec2, b: Vec2| (a - b).length();
    for _ in 0..TWO_OPT_PASSES {
        let mut improved = false;
        for i in 0..n {
            for j in i + 2..=n {
                let (a, b) = (pos(tour, i), pos(tour, i + 1));
                let c = pos(tour, j);
                // Edge (j, j + 1) exists unless j is the last point (an open end).
                let delta = if j < n {
                    let e = pos(tour, j + 1);
                    d(a, c) + d(b, e) - d(a, b) - d(c, e)
                } else {
                    d(a, c) - d(a, b)
                };
                if delta < -1e-9 {
                    // Reverse positions i+1..=j, which are tour[i..j].
                    if let Some(s) = tour.get_mut(i..j) {
                        s.reverse();
                    }
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// The shortest open path from `start` through all points, by brute force (small n).
    fn best(start: Vec2, pts: &[Vec2]) -> f64 {
        fn go(at: Vec2, left: &mut Vec<Vec2>, acc: f64, best: &mut f64) {
            if acc >= *best {
                return;
            }
            if left.is_empty() {
                *best = acc;
                return;
            }
            for k in 0..left.len() {
                let p = left.remove(k);
                go(p, left, acc + (p - at).length(), best);
                left.insert(k, p);
            }
        }
        let mut b = f64::MAX;
        go(start, &mut pts.to_vec(), 0.0, &mut b);
        b
    }

    #[test]
    fn a_hole_grid_is_walked_without_detours() {
        // 6 x 5 holes 10 apart, given in a scrambled order; start near a corner.
        let mut pts = Vec::new();
        for k in 0..30u64 {
            let s = (k * 17) % 30;
            pts.push(v((s % 6) as f64 * 10.0, (s / 6) as f64 * 10.0));
        }
        let start = v(-5.0, -5.0);
        let t = order(start, &pts, &pts);
        let mut sorted = t.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..30).collect::<Vec<_>>());
        // The best open path: 29 steps of 10 plus the way to the corner.
        let optimum = 290.0 + 50f64.sqrt();
        let len = path_length(start, &pts, &t);
        assert!(len <= 1.10 * optimum, "{len} vs {optimum}");
    }

    #[test]
    fn small_random_sets_are_near_optimal() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut worst: f64 = 1.0;
        let mut total = 0.0;
        let cases = 60;
        for _ in 0..cases {
            let n = 3 + (rnd() * 6.0) as usize;
            let pts: Vec<Vec2> = (0..n).map(|_| v(100.0 * rnd(), 100.0 * rnd())).collect();
            let start = v(0.0, 0.0);
            let t = order(start, &pts, &pts);
            let ratio = path_length(start, &pts, &t) / best(start, &pts);
            worst = worst.max(ratio);
            total += ratio;
        }
        assert!(
            total / cases as f64 <= 1.03,
            "mean {}",
            total / cases as f64
        );
        assert!(worst <= 1.15, "worst {worst}");
    }

    #[test]
    fn order_is_deterministic_and_handles_edge_cases() {
        assert!(order(v(0.0, 0.0), &[], &[]).is_empty());
        let same = [v(1.0, 1.0); 4];
        assert_eq!(order(v(0.0, 0.0), &same, &same), [0, 1, 2, 3]);
        // Groups entered and left at different points chain exit to entry, no 2-opt.
        let entries = [v(0.0, 0.0), v(10.0, 0.0), v(20.0, 0.0)];
        let exits = [v(10.0, 5.0), v(20.0, 5.0), v(30.0, 5.0)];
        assert_eq!(order(v(-1.0, 0.0), &entries, &exits), [0, 1, 2]);
        // Many points, repeated: the same order every time.
        let pts: Vec<Vec2> = (0..5000)
            .map(|k| v((k * 37 % 101) as f64, (k * 53 % 97) as f64))
            .collect();
        assert_eq!(
            order(v(0.0, 0.0), &pts, &pts),
            order(v(0.0, 0.0), &pts, &pts)
        );
    }
}
