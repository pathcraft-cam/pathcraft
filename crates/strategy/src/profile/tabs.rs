//! Profile tabs: where they sit on a tool-centre loop, and how much wall each one keeps.
//!
//! Source: no published algorithm; elementary geometry of the disc and the placement rule of
//! architecture §3 ("Tabs and tab placement", D47). A tab is a span of the loop that stays
//! uncut below the tab top. What it leaves is the slot over the span less the discs the tool
//! cuts at the ends of the stretches beside it, so it holds the part only where the loop runs
//! along the part's wall: where the tool turns about a corner of the part (a *pivot*: an arc of
//! the loop, bending towards the material that remains, whose radius is the offset) every tool
//! position touches that one corner, and a tab there keeps no wall at all.
//!
//! Placement ([`place`]). The loop is divided into *seats*: the stretches that run along one
//! region's wall without a pivot. On a loop around one region these are the loop less its
//! pivots; on a loop that goes around several regions (they are closer together than the tool)
//! a point of the loop belongs to the region whose outline is nearest, a region's *runs* are its
//! points in loop order, and its seats are its runs less the pivots and less the places where
//! the tool does not touch its outline (the loop crossing the mouth of a gap). Tab k of a
//! region is centred at (k + ½)·Lᵢ/n along its runs (Lᵢ their length; on a loop of its own, the
//! loop). A tab whose span does not lie within one seat moves along the runs to the nearest
//! place where it does (backwards on ties), not before the end of the tab placed before it. A
//! tab is never divided between two runs.
//!
//! Measure ([`held`]). The held width of a tab is the length of the wall of the cut, on the side
//! of the material that remains, that no tool position of the levels below the tab top
//! reaches. It is measured [`PROBE`] mm inside the slot (on the wall itself the end discs only
//! touch), from the loop's own geometry: beside a line the wall is the line moved sideways,
//! beside an arc the concentric arc, whose length is the span's scaled by the radii.

use crate::track::LINEARIZE_TOL;
use crate::track::Traced;
use pathcraft_geom::Cancel;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_job::Tabs;

/// How far (mm) inside the slot, from the wall of the cut, the held width is measured.
pub(super) const PROBE: f64 = 0.05;
/// A tab holds when it keeps at least this share of its width as wall. On a straight wall a tab
/// keeps its width less 2·√(2·r·[`PROBE`]) at its ends (4 mm with a 6 mm tool: 2.9 mm); under a
/// quarter, the end discs have taken nearly all of it.
pub(super) const MIN_HELD: f64 = 0.25;
/// Most tabs on one loop.
pub(super) const MAX_TABS: u32 = 10_000;
/// Most distance tests when a loop is divided between regions, and when the tabs are measured.
pub(super) const MAX_WORK: usize = 200_000_000;

/// Lengths closer than this (mm) are equal.
const EPS: f64 = 1e-9;
/// An arc whose radius is within this (mm) of the offset is a pivot.
const PIVOT_TOL: f64 = 1e-6;
/// The tool touches an outline when its centre is within the offset plus this (mm): the loop's
/// and the outline's linearisations.
const TOUCH_TOL: f64 = 2.0 * LINEARIZE_TOL + 1e-6;
/// A shared loop is sampled at least this often along its length.
const SHARE_SAMPLES: f64 = 4096.0;
/// Bisection steps to the place where a shared loop passes from one region to the next.
const BISECTIONS: usize = 40;
/// Samples along a tab when it is measured.
const HOLD_SAMPLES: f64 = 1024.0;
/// Finest sampling step (mm) along a tab.
const HOLD_STEP: f64 = 0.002;

/// Why a loop's tabs could not be placed or measured.
#[derive(Debug)]
pub(super) enum TabError {
    Cancelled,
    /// The loop is too long to divide between its regions, or to measure its tabs.
    TooLarge,
    /// More than [`MAX_TABS`] tabs.
    TooMany,
    /// The tabs of region `owner` are together wider than its `length` mm of the loop.
    NoRoom {
        owner: usize,
        length: f64,
    },
    /// Region `owner` has no seat left for one of its tabs; its longest is `longest` mm.
    NoSeat {
        owner: usize,
        longest: f64,
    },
}

/// A tab: the span `s0..s1` along the linearised loop from its start (`s1` may lie beyond the
/// loop's length), and the region it holds (a position among the loop's owners).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Span {
    pub s0: f64,
    pub s1: f64,
    pub owner: usize,
}

/// The tabs of one loop, in loop order, and the owners that have none of the loop.
#[derive(Debug, Default)]
pub(super) struct Placed {
    pub spans: Vec<Span>,
    pub absent: Vec<usize>,
}

/// Shortest distance from `p` to the segment `a b`.
pub(super) fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Shortest distance from `p` to `edges` (infinite when there are none).
fn distance(p: Vec2, edges: &[(Vec2, Vec2)]) -> f64 {
    edges
        .iter()
        .map(|&(a, b)| segment_distance(p, a, b))
        .fold(f64::INFINITY, f64::min)
}

/// A piece of the loop with one owner, along the wall (`wall`) or not.
#[derive(Debug, Clone, Copy)]
struct Seg {
    a: f64,
    b: f64,
    owner: usize,
    wall: bool,
}

/// Adds a piece, joining it to the last when they are alike and meet.
fn push_seg(out: &mut Vec<Seg>, s: Seg) {
    if s.b - s.a <= 0.0 {
        return;
    }
    match out.last_mut() {
        Some(last) if last.owner == s.owner && last.wall == s.wall && s.a - last.b <= EPS => {
            last.b = s.b;
        }
        _ => out.push(s),
    }
}

/// Whether edge `edge` of the loop is part of a pivot: an arc of radius `off` bending towards
/// the side `keep` of the material that remains.
fn pivot(path: &Traced, edge: usize, off: f64, keep: Option<Side>) -> bool {
    let Some(keep) = keep else {
        return false;
    };
    path.arc_at(edge).is_some_and(|(_, radius, ccw)| {
        (radius - off).abs() <= PIVOT_TOL && ccw == (keep == Side::Left)
    })
}

/// The loop divided into pieces by owner and by whether the tool runs along the owner's wall.
/// With fewer than two `owners` (their outlines' edges) the whole loop is owner 0's.
fn segments(
    path: &Traced,
    off: f64,
    keep: Option<Side>,
    owners: &[Vec<(Vec2, Vec2)>],
    cancel: &Cancel,
) -> Result<Vec<Seg>, TabError> {
    let mut out: Vec<Seg> = Vec::new();
    if owners.len() < 2 {
        for i in 0..path.lin.len().saturating_sub(1) {
            let (Some(&a), Some(&b)) = (path.cum.get(i), path.cum.get(i + 1)) else {
                continue;
            };
            let wall = !pivot(path, i, off, keep);
            push_seg(
                &mut out,
                Seg {
                    a,
                    b,
                    owner: 0,
                    wall,
                },
            );
        }
        return Ok(out);
    }
    let total = path.length();
    let outline_edges: usize = owners.iter().map(Vec::len).sum::<usize>().max(1);
    let mut work = MAX_WORK;
    // The owner of a point (the nearest outline, the first on ties) and whether the tool
    // touches it there.
    let mut state = |p: Vec2| -> Option<(usize, bool)> {
        work = work.checked_sub(outline_edges)?;
        let mut best = (0usize, f64::INFINITY);
        for (o, edges) in owners.iter().enumerate() {
            let d = distance(p, edges);
            if d < best.1 {
                best = (o, d);
            }
        }
        Some((best.0, best.1 <= off + TOUCH_TOL))
    };
    let step = (total / SHARE_SAMPLES).max(0.01);
    for (i, (a, b)) in path.edges().enumerate() {
        if i % 64 == 0 {
            cancel.check().map_err(|_| TabError::Cancelled)?;
        }
        let (Some(&s0), Some(&s1)) = (path.cum.get(i), path.cum.get(i + 1)) else {
            continue;
        };
        let len = s1 - s0;
        if len.is_nan() || len <= 0.0 {
            continue;
        }
        let on_wall = !pivot(path, i, off, keep);
        // `len / step` is at most `SHARE_SAMPLES`.
        let m = ((len / step).ceil() as usize).clamp(1, SHARE_SAMPLES as usize);
        let at = |t: f64| a + (b - a) * t;
        // The piece being gathered: its start and its state.
        let mut from = 0.0;
        let mut st = state(a).ok_or(TabError::TooLarge)?;
        for j in 1..=m {
            let t = j as f64 / m as f64;
            let here = state(at(t)).ok_or(TabError::TooLarge)?;
            if here == st {
                continue;
            }
            // The state changes between the last sample and this one.
            let (mut lo, mut hi) = ((j - 1) as f64 / m as f64, t);
            for _ in 0..BISECTIONS {
                let mid = 0.5 * (lo + hi);
                if state(at(mid)).ok_or(TabError::TooLarge)? == st {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            push_seg(
                &mut out,
                Seg {
                    a: s0 + len * from,
                    b: s0 + len * hi,
                    owner: st.0,
                    wall: st.1 && on_wall,
                },
            );
            from = hi;
            st = here;
        }
        push_seg(
            &mut out,
            Seg {
                a: s0 + len * from,
                b: s1,
                owner: st.0,
                wall: st.1 && on_wall,
            },
        );
    }
    Ok(out)
}

/// A seat in the coordinate along its owner's runs (`x0..x1`); the loop position of `x` is
/// `x + shift`.
#[derive(Debug, Clone, Copy)]
struct Seat {
    x0: f64,
    x1: f64,
    shift: f64,
}

/// The place nearest to `c`, not before `floor`, among the `rooms` (sorted, apart): the place
/// and its room. The earlier of two equally near.
fn nearest(rooms: &[Seat], c: f64, floor: f64) -> Option<(f64, Seat)> {
    let from = c.max(floor);
    // The first room that ends at or after `from`: `from` itself, or the room's start.
    let j = rooms.partition_point(|r| r.x1 < from);
    let ahead = rooms.get(j).map(|r| (r.x0.max(from), *r));
    // The room before it ends before `c`: its end, when the floor allows.
    let behind = j
        .checked_sub(1)
        .and_then(|i| rooms.get(i))
        .filter(|r| r.x1 >= floor && floor <= c)
        .map(|r| (r.x1, *r));
    match (behind, ahead) {
        (Some(b), Some(a)) => Some(if c - b.0 <= a.0 - c { b } else { a }),
        (b, a) => b.or(a),
    }
}

/// The tabs on the closed loop `path`: every region the loop goes around keeps its
/// `tabs.count` tabs, each within one seat (module docs). `off`: the offset of the loop from
/// the outlines; `keep`: the side of the material that remains; `owners`: the linearised
/// outlines of the regions that share the loop (none or one: the loop is one region's).
pub(super) fn place(
    path: &Traced,
    tabs: &Tabs,
    off: f64,
    keep: Option<Side>,
    owners: &[Vec<(Vec2, Vec2)>],
    cancel: &Cancel,
) -> Result<Placed, TabError> {
    if tabs.count > MAX_TABS {
        return Err(TabError::TooMany);
    }
    let total = path.length();
    let w = tabs.width;
    let n = tabs.count.max(1) as f64;
    // A width that is no length, or a loop without one, has no place (never a silent none).
    let sane = w > 0.0 && w.is_finite() && total > 0.0 && total.is_finite();
    if !sane {
        return Err(TabError::NoRoom {
            owner: 0,
            length: total,
        });
    }
    let segs = segments(path, off, keep, owners, cancel)?;
    // The loop twice over, so that a piece across the loop's start is one piece.
    let mut twice: Vec<Seg> = Vec::with_capacity(segs.len().saturating_mul(2));
    for turn in [0.0, total] {
        for s in &segs {
            push_seg(
                &mut twice,
                Seg {
                    a: s.a + turn,
                    b: s.b + turn,
                    ..*s
                },
            );
        }
    }
    // Runs of one owner: (owner, start, end); a run across the loop's start ends beyond it.
    let mut runs: Vec<(usize, f64, f64)> = Vec::new();
    for s in &segs {
        match runs.last_mut() {
            Some(last) if last.0 == s.owner => last.2 = s.b,
            _ => runs.push((s.owner, s.a, s.b)),
        }
    }
    if runs.len() > 1
        && let Some(&first) = runs.first()
        && let Some(last) = runs.last_mut()
        && first.0 == last.0
    {
        last.2 = total + first.2;
        runs.remove(0);
    }
    let mut placed = Placed::default();
    for o in 0..owners.len().max(1) {
        let own: Vec<(f64, f64)> = runs
            .iter()
            .filter(|r| r.0 == o)
            .map(|r| (r.1, r.2))
            .collect();
        if own.is_empty() {
            placed.absent.push(o);
            continue;
        }
        let length: f64 = own.iter().map(|r| r.1 - r.0).sum();
        let fits = w < length / n;
        if !fits {
            return Err(TabError::NoRoom { owner: o, length });
        }
        // The nominal centres along the runs, and the seats in the same coordinate.
        let mut centres: Vec<f64> = (0..tabs.count)
            .map(|k| (f64::from(k) + 0.5) * length / n)
            .collect();
        let whole = runs.len() == 1;
        let mut seats: Vec<Seat> = Vec::new();
        if whole && segs.iter().all(|s| s.wall) {
            // The whole loop is one seat without an end: every tab stays where it is.
            seats.push(Seat {
                x0: f64::NEG_INFINITY,
                x1: f64::INFINITY,
                shift: 0.0,
            });
        } else if whole {
            // The loop from the end of its first stretch that is no wall, once round.
            let origin = segs.iter().find(|s| !s.wall).map_or(0.0, |s| s.b);
            for s in &twice {
                if s.wall && s.a >= origin - EPS && s.b <= origin + total + EPS {
                    seats.push(Seat {
                        x0: s.a - origin,
                        x1: s.b - origin,
                        shift: origin,
                    });
                }
            }
            for c in &mut centres {
                *c = (*c - origin).rem_euclid(total);
            }
            centres.sort_by(f64::total_cmp);
        } else {
            let mut before = 0.0;
            for &(a, b) in &own {
                for s in &twice {
                    if s.wall && s.owner == o && s.a >= a - EPS && s.b <= b + EPS {
                        seats.push(Seat {
                            x0: before + (s.a - a),
                            x1: before + (s.b - a),
                            shift: a - before,
                        });
                    }
                }
                before += b - a;
            }
        }
        // Where a tab's centre may be: the seats less half a width at either end.
        let longest = seats.iter().map(|s| s.x1 - s.x0).fold(0.0, f64::max);
        let rooms: Vec<Seat> = seats
            .iter()
            .filter(|s| s.x1 - s.x0 >= w - EPS)
            .map(|s| Seat {
                x0: s.x0 + w / 2.0,
                x1: (s.x1 - w / 2.0).max(s.x0 + w / 2.0),
                shift: s.shift,
            })
            .collect();
        let mut floor = f64::NEG_INFINITY;
        for &c in &centres {
            let Some((x, room)) = nearest(&rooms, c, floor) else {
                return Err(TabError::NoSeat { owner: o, longest });
            };
            floor = x + w;
            let s0 = (x - w / 2.0 + room.shift).rem_euclid(total);
            placed.spans.push(Span {
                s0,
                s1: s0 + w,
                owner: o,
            });
        }
    }
    // In loop order; spans that meet are one.
    placed.spans.sort_by(|x, y| x.s0.total_cmp(&y.s0));
    let mut out: Vec<Span> = Vec::with_capacity(placed.spans.len());
    for s in placed.spans.drain(..) {
        match out.last_mut() {
            Some(last) if s.s0 - last.s1 <= EPS => last.s1 = last.s1.max(s.s1),
            _ => out.push(s),
        }
    }
    if out.len() > 1
        && let Some(&first) = out.first()
        && let Some(last) = out.last_mut()
        && first.s0 + total - last.s1 <= EPS
    {
        last.s1 = last.s1.max(first.s1 + total);
        out.remove(0);
    }
    placed.spans = out;
    Ok(placed)
}

/// The linearised loop from length `s0` to `s1` (`s0` within the loop, `s1` at most one round
/// on).
pub(super) fn lin_between(path: &Traced, s0: f64, s1: f64) -> Vec<Vec2> {
    let total = path.length();
    let mut out = vec![path.locate(s0).p];
    let mut inner = |lo: f64, hi: f64| {
        let first = path.cum.partition_point(|&c| c <= lo);
        for (c, p) in path.cum.iter().zip(&path.lin).skip(first) {
            if *c >= hi {
                break;
            }
            out.push(*p);
        }
    };
    if s1 > total {
        inner(s0, f64::INFINITY);
        inner(0.0, s1 - total);
    } else {
        inner(s0, s1);
    }
    out.push(path.locate(s1).p);
    out
}

/// Cells along each side of the grid of [`Cuts`].
const GRID: usize = 256;

/// The tool-centre edges that are cut below the tab top, on every loop, in a grid of square
/// cells, so that a tab is measured against the edges near it only.
pub(super) struct Cuts {
    edges: Vec<(Vec2, Vec2)>,
    min: Vec2,
    cell: f64,
    nx: usize,
    ny: usize,
    /// Per cell (row by row), the edges with a point in it.
    cells: Vec<Vec<u32>>,
}

impl Cuts {
    /// The grid over `edges`; its cells are at least `reach` mm wide. `None` for more edges
    /// than it can number.
    pub fn new(edges: Vec<(Vec2, Vec2)>, reach: f64) -> Option<Cuts> {
        let (mut lo, mut hi) = (
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for &(a, b) in &edges {
            for p in [a, b] {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        if edges.is_empty() {
            (lo, hi) = (Vec2::ZERO, Vec2::ZERO);
        }
        let side = (hi.x - lo.x).max(hi.y - lo.y);
        let cell = (side / GRID as f64).max(reach).max(1e-3);
        if !cell.is_finite() {
            return None;
        }
        let count = |extent: f64| ((extent / cell).floor() as usize).min(GRID) + 1;
        let mut cuts = Cuts {
            edges: Vec::new(),
            min: lo,
            cell,
            nx: count(hi.x - lo.x),
            ny: count(hi.y - lo.y),
            cells: Vec::new(),
        };
        cuts.cells = vec![Vec::new(); cuts.nx.saturating_mul(cuts.ny)];
        for (i, &(a, b)) in edges.iter().enumerate() {
            let id = u32::try_from(i).ok()?;
            // Points at most half a cell apart along the edge: at most 2·√2·GRID steps.
            let steps = (((b - a).length() / (0.5 * cell)).ceil() as usize).clamp(1, 4 * GRID);
            let mut last = usize::MAX;
            for j in 0..=steps {
                let k = cuts.index(a + (b - a) * (j as f64 / steps as f64));
                if k != last {
                    if let Some(c) = cuts.cells.get_mut(k) {
                        c.push(id);
                    }
                    last = k;
                }
            }
        }
        cuts.edges = edges;
        Some(cuts)
    }

    /// The column and the row of the cell of `p` (the nearest cell for a point outside).
    fn cell_of(&self, p: Vec2) -> (usize, usize) {
        let at =
            |x: f64, n: usize| ((x / self.cell).floor().max(0.0) as usize).min(n.saturating_sub(1));
        (at(p.x - self.min.x, self.nx), at(p.y - self.min.y, self.ny))
    }

    fn index(&self, p: Vec2) -> usize {
        let (ix, iy) = self.cell_of(p);
        iy * self.nx + ix
    }

    /// The edges that may pass through the box `lo..hi` (every edge that does, and others
    /// near it).
    fn near(&self, lo: Vec2, hi: Vec2) -> Vec<(Vec2, Vec2)> {
        // An edge through the box has one of its points, half a cell apart, within a quarter
        // of a cell of it.
        let margin = Vec2::new(0.5 * self.cell, 0.5 * self.cell);
        let (x0, y0) = self.cell_of(lo - margin);
        let (x1, y1) = self.cell_of(hi + margin);
        let mut ids: Vec<u32> = Vec::new();
        for iy in y0..=y1 {
            for ix in x0..=x1 {
                if let Some(c) = self.cells.get(iy * self.nx + ix) {
                    ids.extend(c);
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .filter_map(|&i| self.edges.get(i as usize).copied())
            .collect()
    }
}

/// What [`held`] measures a tab against.
pub(super) struct Hold<'a> {
    pub path: &'a Traced,
    /// The tab's span along the loop.
    pub span: (f64, f64),
    /// The side of the travel the wall is measured on.
    pub side: Side,
    /// The radius the tool cuts.
    pub radius: f64,
    /// Every tool-centre edge that is cut below the tab top, on every loop.
    pub cuts: &'a Cuts,
    /// The outline of the region the tab holds and how far from it the measured wall lies at
    /// most, where the loop goes around several regions.
    pub wall: Option<(&'a [(Vec2, Vec2)], f64)>,
    /// The measure stops once it has found this much (mm).
    pub enough: f64,
}

/// The held width (mm) of a tab: the length of the wall of the cut beside its span, on
/// `h.side`, [`PROBE`] mm inside the slot, that no cut reaches (module docs). Stops at
/// `h.enough`. `work`: distance tests left, taken off.
pub(super) fn held(h: &Hold, work: &mut usize) -> Result<f64, TabError> {
    let (s0, s1) = h.span;
    let total = h.path.length();
    let probe = PROBE.min(h.radius / 2.0);
    let reach = h.radius - probe;
    let span: Vec<(Vec2, Vec2)> = lin_between(h.path, s0, s1)
        .windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .collect();
    // The cuts that can reach the wall beside the span.
    let (mut lo, mut hi) = (
        Vec2::new(f64::INFINITY, f64::INFINITY),
        Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for &(a, b) in &span {
        for p in [a, b] {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
    }
    let pad = 2.0 * h.radius + 1.0;
    let (lo, hi) = (
        Vec2::new(lo.x - pad, lo.y - pad),
        Vec2::new(hi.x + pad, hi.y + pad),
    );
    let within = |a: Vec2, b: Vec2| {
        a.x.max(b.x) >= lo.x && a.x.min(b.x) <= hi.x && a.y.max(b.y) >= lo.y && a.y.min(b.y) <= hi.y
    };
    let near = h.cuts.near(lo, hi);
    // The outline's edges near the span (none: no wall of the region's is near).
    let wall: Option<(Vec<(Vec2, Vec2)>, f64)> = match h.wall {
        Some((edges, d)) => {
            *work = work.checked_sub(edges.len()).ok_or(TabError::TooLarge)?;
            let own = edges.iter().filter(|e| within(e.0, e.1)).copied().collect();
            Some((own, d))
        }
        None => None,
    };
    let per_sample = near
        .len()
        .saturating_add(span.len())
        .saturating_add(wall.as_ref().map_or(0, |w| w.0.len()))
        .max(1);
    let step = ((s1 - s0) / HOLD_SAMPLES).max(HOLD_STEP);
    let left = h.side == Side::Left;
    let mut sum = 0.0;
    // The span's part on each edge of the loop; a span across the loop's start in two parts.
    let parts = if s1 > total {
        [(s0, total), (0.0, s1 - total)]
    } else {
        [(s0, s1), (0.0, 0.0)]
    };
    for (from, to) in parts {
        let first = h.path.cum.partition_point(|&c| c <= from).saturating_sub(1);
        for i in first..h.path.lin.len().saturating_sub(1) {
            let (Some(&c0), Some(&c1), Some(&a), Some(&b)) = (
                h.path.cum.get(i),
                h.path.cum.get(i + 1),
                h.path.lin.get(i),
                h.path.lin.get(i + 1),
            ) else {
                break;
            };
            if c0 >= to {
                break;
            }
            let (x0, x1) = (c0.max(from), c1.min(to));
            let len = c1 - c0;
            if !(x1 > x0 && len > 0.0) {
                continue;
            }
            let dir = (b - a) * (1.0 / len);
            let normal = if left { dir.perp() } else { -dir.perp() };
            let arc = h.path.arc_at(i);
            // `(x1 - x0) / step` is at most `HOLD_SAMPLES`.
            let m = (((x1 - x0) / step).ceil() as usize).clamp(1, HOLD_SAMPLES as usize);
            let ds = (x1 - x0) / m as f64;
            for j in 0..m {
                let s = x0 + (j as f64 + 0.5) * ds;
                let p = a + (b - a) * ((s - c0) / len);
                // The wall point beside `p` and the wall's length per length of the loop.
                let (q, scale) = match arc {
                    Some((centre, radius, ccw)) => {
                        let rho = if ccw == left {
                            radius - reach
                        } else {
                            radius + reach
                        };
                        let out = p - centre;
                        let l = out.length();
                        if !(rho > 0.0 && l > 0.0 && radius > 0.0) {
                            continue;
                        }
                        (centre + out * (rho / l), rho / radius)
                    }
                    None => (p + normal * reach, 1.0),
                };
                *work = work.checked_sub(per_sample).ok_or(TabError::TooLarge)?;
                // On the wall of the slot over this span, uncut, and the region's own wall.
                let stands = distance(q, &span) >= reach - TOUCH_TOL
                    && distance(q, &near) > h.radius + LINEARIZE_TOL
                    && wall
                        .as_ref()
                        .is_none_or(|(edges, d)| distance(q, edges) <= *d);
                if stands {
                    sum += ds * scale;
                    if sum >= h.enough {
                        return Ok(sum);
                    }
                }
            }
        }
    }
    Ok(sum)
}
