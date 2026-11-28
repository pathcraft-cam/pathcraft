//! The cutter-location net: drop-cutter heights on a grid over the stock, computed once for
//! every level, the contours of one level traced through it, and the placement of loop vertices
//! beside the level's boundary.
//!
//! Source: Z-constant contouring of a CL-net, S. C. Park, "Tool-path generation for Z-constant
//! contour machining", Computer-Aided Design 35(1), 2003: cutter locations from the drop-cutter
//! on a grid of lines, the level's contour segments where the net crosses the level, linked
//! into loops. The segments of a cell, its saddles decided by a sample at its centre, follow
//! marching squares, the 2D case of W. E. Lorensen and H. E. Cline, "Marching cubes: a high
//! resolution 3D surface construction algorithm", SIGGRAPH 1987. Each crossing is located on its
//! grid edge with the base cutter by the Illinois variant of regula falsi (M. Dowell and
//! P. Jarratt, "A modified regula falsi method for computing the root of an equation", BIT 11,
//! 1971), safeguarded by bisection. The vertex is then moved off that boundary point along the
//! boundary's normal there, which is the horizontal direction from the contact point to the
//! tool axis (the cutter-location function's gradient is the profile's slope towards the
//! contact), by the vertex cutter's growth, and kept only where the vertex cutter is measured
//! free; elsewhere the vertex cutter itself is searched outwards.
//!
//! A node is *blocked* at a level when the base cutter's location there lies above the level's
//! limit; the border nodes count as blocked, so every loop closes inside the net. Loops run
//! with the blocked side on their left.
//!
//! Tracing a level's contours is a long step on a fine net, so `Net::contours` checks the
//! command's cancellation token before each row of cells and before each crossing it locates (a
//! search of some dozens of drops; M2e.9); a check only reads the token, so an uncancelled trace
//! is the same with or without it.

use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Contact;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use std::collections::BTreeMap;

/// The search for a boundary stops when its bracket is this short (mm).
pub(crate) const BISECT_TOL: f64 = 1e-6;
/// Steps of that search at most (the bracket halves at least every third step).
const MAX_BISECT: usize = 96;

/// Why no vertex was found.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlaceError {
    Drop(DropError),
    /// No free point for the vertex cutter near `at` (a feature finer than the margin).
    Unresolved {
        at: Vec2,
    },
    /// The command's cancellation token was set.
    Cancelled,
}

impl From<DropError> for PlaceError {
    fn from(e: DropError) -> Self {
        PlaceError::Drop(e)
    }
}

/// The cutter location above `p`, `None` where no triangle is within reach.
fn contact(dc: &DropCutter, p: Vec2) -> Result<Option<Contact>, DropError> {
    dc.drop_at(Vec3::new(p.x, p.y, 0.0))
}

/// The cutter location (tip height) above `p`, `−∞` where no triangle is within reach.
pub(crate) fn height(dc: &DropCutter, p: Vec2) -> Result<f64, DropError> {
    Ok(contact(dc, p)?.map_or(f64::NEG_INFINITY, |c| c.tip.z))
}

/// The boundary between `free` (at or below `limit`) and `blocked` (above it) on the segment
/// between them, from the free side, to within [`BISECT_TOL`], with the contact at the blocked
/// end of the final bracket (the part that blocks there): the Illinois variant of regula falsi on
/// the heights, with a bisection step every third step and wherever a height is not finite, so
/// the bracket always shrinks.
pub(crate) fn bisect(
    dc: &DropCutter,
    free: Vec2,
    blocked: Vec2,
    limit: f64,
) -> Result<(Vec2, Option<Contact>), DropError> {
    let (mut a, mut b) = (free, blocked);
    let mut fa = height(dc, a)? - limit;
    let mut cb = contact(dc, b)?;
    let mut fb = cb.map_or(f64::NEG_INFINITY, |c| c.tip.z) - limit;
    let mut side = 0i8;
    for k in 0..MAX_BISECT {
        if (b - a).length() <= BISECT_TOL {
            break;
        }
        let t = if k % 3 == 2 || !(fa.is_finite() && fb.is_finite()) || fb <= fa {
            0.5
        } else {
            (fa / (fa - fb)).clamp(0.01, 0.99)
        };
        let x = a + (b - a) * t;
        let cx = contact(dc, x)?;
        let fx = cx.map_or(f64::NEG_INFINITY, |c| c.tip.z) - limit;
        if fx > 0.0 {
            (b, fb, cb) = (x, fx, cx);
            if side < 0 {
                fa *= 0.5;
            }
            side = -1;
        } else {
            (a, fa) = (x, fx);
            if side > 0 {
                fb *= 0.5;
            }
            side = 1;
        }
    }
    Ok((a, cb))
}

/// The cutters a level is traced with.
pub(crate) struct Cutters<'a> {
    /// Decides the net's nodes and locates the boundary (the cheapest: the tool's own shape).
    pub base: DropCutter<'a>,
    /// The base cutter grown by `gap` in the plane: loop vertices must be free for it.
    pub vertex: DropCutter<'a>,
    pub gap: f64,
    /// How far a vertex is searched for at most (mm).
    pub reach: f64,
}

impl Cutters<'_> {
    /// A vertex beside the base cutter's boundary between `free` (base-free) and `blocked`
    /// (base-blocked): the boundary point moved out along its normal by a little more than the
    /// gap, if the vertex cutter is free there, else the nearest free point the vertex cutter
    /// finds outwards from it.
    pub fn place(&self, free: Vec2, blocked: Vec2, limit: f64) -> Result<Vec2, PlaceError> {
        let (b, c) = bisect(&self.base, free, blocked, limit)?;
        let away = free - blocked;
        let fallback = unit(away).unwrap_or(Vec2::new(1.0, 0.0));
        let n = c
            .and_then(|c| unit(b - c.point.xy()))
            .filter(|n| n.dot(away) >= 0.0)
            .unwrap_or(fallback);
        let x = b + n * (self.gap * 1.01 + BISECT_TOL);
        if height(&self.vertex, x)? <= limit {
            return Ok(x);
        }
        let mut found = match self.search(x, n, limit) {
            Err(PlaceError::Unresolved { .. }) if n != fallback => self.search(b, fallback, limit),
            r => r,
        };
        // Another part of the boundary may run along the search's line within the gap (a wall
        // parallel to a line of the net, the vertex cutter's width from it): no step along the
        // line leaves it, a step across does.
        let across = Vec2::new(-n.y, n.x);
        for side in [across, -across] {
            if matches!(found, Err(PlaceError::Unresolved { .. })) {
                found = self.search(x, side, limit);
            }
        }
        found
    }

    /// `p` if the vertex cutter is free there, else the nearest free point from it along the
    /// unit direction `n` (doubling steps from the gap, then the boundary between).
    pub fn search(&self, p: Vec2, n: Vec2, limit: f64) -> Result<Vec2, PlaceError> {
        if height(&self.vertex, p)? <= limit {
            return Ok(p);
        }
        let mut blocked = p;
        let mut s = self.gap;
        while s <= self.reach {
            let q = p + n * s;
            if height(&self.vertex, q)? <= limit {
                return Ok(bisect(&self.vertex, q, blocked, limit)?.0);
            }
            blocked = q;
            s *= 2.0;
        }
        Err(PlaceError::Unresolved { at: p })
    }

    /// A vertex near `p`, a point on a move that may touch the part, on the move's free side
    /// (the unit direction `n`): `p` itself if the vertex cutter is free there; else the base
    /// cutter's boundary is looked for along `n` through `p`, a little beyond the gap either
    /// way, and the vertex placed beside it ([`Cutters::place`]); failing that, the vertex
    /// cutter is searched outwards from `p`.
    pub fn push(&self, p: Vec2, n: Vec2, limit: f64) -> Result<Vec2, PlaceError> {
        if height(&self.vertex, p)? <= limit {
            return Ok(p);
        }
        let base_blocked = height(&self.base, p)? > limit;
        let dir = if base_blocked { n } else { -n };
        let mut last = p;
        let mut s = self.gap * 0.5;
        while s <= 4.0 * self.gap {
            let q = p + dir * s;
            if (height(&self.base, q)? > limit) != base_blocked {
                let (free, blocked) = if base_blocked { (q, last) } else { (last, q) };
                return self.place(free, blocked, limit);
            }
            last = q;
            s *= 2.0;
        }
        self.search(p, n, limit)
    }
}

fn unit(v: Vec2) -> Option<Vec2> {
    let l = v.length();
    (l > 1e-12).then(|| v * (1.0 / l))
}

/// The base cutter's heights on the nodes `origin + (i·h, j·h)`, `0 ≤ i ≤ nx`, `0 ≤ j ≤ ny`,
/// computed once for every level.
pub(crate) struct Net {
    pub origin: Vec2,
    pub h: f64,
    pub nx: usize,
    pub ny: usize,
    /// Row by row; `+∞` on the border.
    values: Vec<f64>,
}

impl Net {
    /// The net from `origin` with spacing `h` (`nx` by `ny` cells), heights by `base`, and
    /// `base`'s drops on its nodes, row by row.
    pub fn new(
        base: &DropCutter,
        origin: Vec2,
        h: f64,
        nx: usize,
        ny: usize,
    ) -> Result<(Net, Vec<Option<Contact>>), DropError> {
        // Row by row on several cores (`crate::par`), each row's drops in order; the first
        // error in row order is the one a single pass over all nodes meets first.
        let rows: Vec<usize> = (0..=ny).collect();
        let row = |&j: &usize| -> Result<Vec<Option<Contact>>, DropError> {
            let points: Vec<Vec3> = (0..=nx)
                .map(|i| {
                    let p = origin + Vec2::new(i as f64 * h, j as f64 * h);
                    Vec3::new(p.x, p.y, 0.0)
                })
                .collect();
            base.drop_many(&points).map_err(|e| match e {
                DropError::BadPoint { index } => DropError::BadPoint {
                    index: j.saturating_mul(nx + 1).saturating_add(index),
                },
                e => e,
            })
        };
        let mut drops: Vec<Option<Contact>> = Vec::with_capacity((nx + 1) * (ny + 1));
        for (j, r) in rows
            .iter()
            .zip(crate::par::map_until(&rows, row, Result::is_err))
        {
            match r {
                Some(r) => drops.extend(r?),
                None => drops.extend(row(j)?),
            }
        }
        let mut values: Vec<f64> = drops
            .iter()
            .map(|c| c.map_or(f64::NEG_INFINITY, |c| c.tip.z))
            .collect();
        for j in 0..=ny {
            for i in 0..=nx {
                if (i == 0 || j == 0 || i == nx || j == ny)
                    && let Some(v) = values.get_mut(j * (nx + 1) + i)
                {
                    *v = f64::INFINITY;
                }
            }
        }
        Ok((
            Net {
                origin,
                h,
                nx,
                ny,
                values,
            },
            drops,
        ))
    }

    /// A net like [`Net::new`]'s with heights only on the nodes `masked` accepts (not on the
    /// border); every other node counts as blocked. `None`, with nothing dropped, when those
    /// are more nodes than `drops` has left, which they are taken from.
    pub fn masked(
        base: &DropCutter,
        origin: Vec2,
        h: f64,
        nx: usize,
        ny: usize,
        masked: &dyn Fn(Vec2) -> bool,
        drops: &mut usize,
    ) -> Result<Option<Net>, DropError> {
        let node = |i: usize, j: usize| origin + Vec2::new(i as f64 * h, j as f64 * h);
        let mut wanted: Vec<(usize, Vec3)> = Vec::new();
        for j in 1..ny {
            for i in 1..nx {
                let p = node(i, j);
                if masked(p) {
                    if wanted.len() >= *drops {
                        return Ok(None);
                    }
                    wanted.push((j * (nx + 1) + i, Vec3::new(p.x, p.y, 0.0)));
                }
            }
        }
        *drops -= wanted.len();
        let points: Vec<Vec3> = wanted.iter().map(|w| w.1).collect();
        let mut values = vec![f64::INFINITY; (nx + 1) * (ny + 1)];
        for ((k, _), c) in wanted.iter().zip(base.drop_many(&points)?) {
            if let Some(v) = values.get_mut(*k) {
                *v = c.map_or(f64::NEG_INFINITY, |c| c.tip.z);
            }
        }
        Ok(Some(Net {
            origin,
            h,
            nx,
            ny,
            values,
        }))
    }

    pub fn node(&self, i: usize, j: usize) -> Vec2 {
        self.origin + Vec2::new(i as f64 * self.h, j as f64 * self.h)
    }

    /// The base cutter's height at node `(i, j)`.
    pub fn value(&self, i: usize, j: usize) -> f64 {
        self.values
            .get(j * (self.nx + 1) + i)
            .copied()
            .unwrap_or(f64::INFINITY)
    }

    /// The cell holding `p`, if inside the net.
    pub fn cell_of(&self, p: Vec2) -> Option<(usize, usize)> {
        let q = (p - self.origin) * (1.0 / self.h);
        if !(q.x >= 0.0 && q.y >= 0.0) {
            return None;
        }
        let (i, j) = (q.x.floor() as usize, q.y.floor() as usize);
        (i < self.nx && j < self.ny).then_some((i, j))
    }

    /// The corners of cell `(i, j)` counter-clockwise from its lower left.
    fn corners(i: usize, j: usize) -> [(usize, usize); 4] {
        [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
    }

    /// Whether every corner of the cell is at or below `limit`.
    pub fn cell_free(&self, i: usize, j: usize, limit: f64) -> bool {
        Net::corners(i, j)
            .iter()
            .all(|&(a, b)| self.value(a, b) <= limit)
    }

    /// The height at the centre of cell `(i, j)`, which decides a saddle.
    fn centre(&self, dc: &DropCutter, i: usize, j: usize) -> Result<f64, DropError> {
        height(dc, self.node(i, j) + Vec2::new(0.5 * self.h, 0.5 * self.h))
    }

    /// The ids of the edges of cell `(i, j)`, counter-clockwise from its bottom: edge k runs
    /// from corner k to corner k + 1.
    fn cell_edges(&self, i: usize, j: usize) -> [usize; 4] {
        let nh = self.nx * (self.ny + 1);
        let h = |i: usize, j: usize| j * self.nx + i;
        let v = |i: usize, j: usize| nh + j * (self.nx + 1) + i;
        [h(i, j), v(i + 1, j), h(i, j + 1), v(i, j)]
    }

    /// The two nodes of edge `id`.
    fn edge_nodes(&self, id: usize) -> ((usize, usize), (usize, usize)) {
        let nh = self.nx * (self.ny + 1);
        if id < nh {
            let (i, j) = (id % self.nx, id / self.nx);
            ((i, j), (i + 1, j))
        } else {
            let k = id - nh;
            let (i, j) = (k % (self.nx + 1), k / (self.nx + 1));
            ((i, j), (i, j + 1))
        }
    }

    /// The closed contours of the level at `limit`, each with the blocked side on its left, as
    /// points free for the vertex cutter beside the boundary, in the order of their first edge.
    /// `cancel` is checked before each row of cells and before each crossing is located.
    pub fn contours(
        &self,
        cut: &Cutters,
        limit: f64,
        cancel: &Cancel,
    ) -> Result<Vec<Vec<Vec2>>, PlaceError> {
        let stop = |_| PlaceError::Cancelled;
        // Contour segments, from the edge where the blocked side is left behind (going
        // counter-clockwise round the cell) to the edge where it is met again.
        let mut next: BTreeMap<usize, usize> = BTreeMap::new();
        for j in 0..self.ny {
            cancel.check().map_err(stop)?;
            for i in 0..self.nx {
                let bl = Net::corners(i, j).map(|(a, b)| self.value(a, b) > limit);
                if bl.iter().all(|&b| b) || bl.iter().all(|&b| !b) {
                    continue;
                }
                let edges = self.cell_edges(i, j);
                // Crossings counter-clockwise: (edge, leaves the blocked side).
                let mut xs: Vec<(usize, bool)> = Vec::with_capacity(4);
                for k in 0..4 {
                    let (Some(&a), Some(&b), Some(&e)) =
                        (bl.get(k), bl.get((k + 1) % 4), edges.get(k))
                    else {
                        continue;
                    };
                    if a != b {
                        xs.push((e, a));
                    }
                }
                let n = xs.len();
                // A saddle (four crossings) joins its blocked corners through the centre when
                // the centre is blocked: each crossing out of the blocked side pairs with the
                // next one round the cell, otherwise with the one before.
                let forward = n != 4 || self.centre(&cut.base, i, j)? > limit;
                for (p, &(e, out)) in xs.iter().enumerate() {
                    if !out {
                        continue;
                    }
                    let q = if forward {
                        (p + 1) % n
                    } else {
                        (p + n - 1) % n
                    };
                    if let Some(&(f, _)) = xs.get(q) {
                        next.insert(e, f);
                    }
                }
            }
        }
        let mut points: BTreeMap<usize, Vec2> = BTreeMap::new();
        let mut used: BTreeMap<usize, ()> = BTreeMap::new();
        let mut loops = Vec::new();
        let starts: Vec<usize> = next.keys().copied().collect();
        for start in starts {
            if used.contains_key(&start) {
                continue;
            }
            let mut ring = Vec::new();
            let mut e = start;
            for _ in 0..=next.len() {
                used.insert(e, ());
                let p = match points.get(&e) {
                    Some(&p) => p,
                    None => {
                        cancel.check().map_err(stop)?;
                        let p = self.crossing(cut, e, limit)?;
                        points.insert(e, p);
                        p
                    }
                };
                if ring.last() != Some(&p) {
                    ring.push(p);
                }
                match next.get(&e) {
                    Some(&f) if f != start => e = f,
                    _ => break,
                }
            }
            while ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() >= 3 {
                loops.push(ring);
            }
        }
        Ok(loops)
    }

    /// The vertex for the crossing on edge `id`: beside the boundary between its nodes, or,
    /// where the blocked node is on the border (no part there to find), at the free node (moved
    /// inwards, or failing that across, until the vertex cutter is free there).
    fn crossing(&self, cut: &Cutters, id: usize, limit: f64) -> Result<Vec2, PlaceError> {
        let ((ai, aj), (bi, bj)) = self.edge_nodes(id);
        let (pa, pb) = (self.node(ai, aj), self.node(bi, bj));
        let (va, vb) = (self.value(ai, aj), self.value(bi, bj));
        let (free, blocked, vblocked) = if va > limit {
            (pb, pa, va)
        } else {
            (pa, pb, vb)
        };
        if vblocked == f64::INFINITY {
            // Inwards first; across, either way, where the room is a strip along that line.
            let inwards = unit(free - blocked).unwrap_or(Vec2::new(1.0, 0.0));
            let across = Vec2::new(-inwards.y, inwards.x);
            let mut found = cut.search(free, inwards, limit);
            for n in [across, -across] {
                if matches!(found, Err(PlaceError::Unresolved { .. })) {
                    found = cut.search(free, n, limit);
                }
            }
            return found;
        }
        cut.place(free, blocked, limit)
    }
}
