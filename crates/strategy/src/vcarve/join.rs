//! A region's centre line as few chains as the cut grooves allow: each level's pieces of the
//! axis cut one after another, the tool travelling between them along the axis it has cut
//! already, at the depth it cut there, instead of leaving the carving.
//!
//! Source: the same medial axis graph as the carving ([`super`]: H. Blum's medial axis
//! transform), walked as in Hierholzer's construction of an Euler trail (C. Hierholzer, "Über
//! die Möglichkeit, einen Linienzug ohne Wiederholung und ohne Unterbrechung zu umfahren",
//! Math. Ann. 6, 1873) and joined by shortest paths through the part already cut (E. W.
//! Dijkstra, "A note on two problems in connexion with graphs", Numer. Math. 1, 1959): the
//! route-inspection idea of covering every edge with as little repeated travel as there is.
//!
//! # Why travelling in the groove is safe
//!
//! The axis is split at every level's depth into pieces on which the depth cut at level j,
//! min(h, l_j), is linear. After a piece is cut at level j, the material the cone sweeps along
//! it at that depth is gone. A cone whose tip is at or above a cut tip at the same point lies
//! inside the cone cut there, and depths linear along a piece stay at or above the cut depths
//! linear along it: a move along a cut piece at its cut depth, or anywhere above it, removes
//! nothing. The tool moves straight up or down only at a node and only within the depth cut
//! there. So the joins re-cut air, the oracle judges them as cuts, and the carving is exactly the
//! carving of the pieces alone.
//!
//! # When a join beats a retract
//!
//! A join of length L along the grooves is taken when L ≤ [`JOIN_PER_DEPTH`] · (d_out + 1 +
//! d_in): d_out the depth the tool would lift from, d_in the depth cut where the walk goes on,
//! 1 mm the rapid standoff linking plunges from. These are the moves a retract makes at the
//! plunge feed; the join runs at the cut feed, so the ratio is cut feed over plunge feed. The
//! strategy does not see the operation's feeds: 3 is the ratio of the corpus' jobs (600 and
//! 200 mm/min). Measured on corpus 22 and 31 (31 in one pass and in four): ratio 2 is fastest on
//! 31 in one pass, 4 on 31 in passes, 3 within 1.5 s of the best on each; without a bound, long
//! joins make 31 in one pass slower than without joins. Rapids are not counted: they favour no
//! join.
//!
//! A join may travel along pieces an earlier chain of the region cut: linking keeps a group's
//! chains in a row and in order (`pathcraft_linking`, `ordered`), and every chain of a region
//! has the region's group.
//!
//! # The walk
//!
//! Each level is walked like an Euler trail: from a node with an odd number of uncut pieces (the
//! shallowest first, so a corner), along the uncut piece of lowest index, as long as one leaves
//! the node where the tool stands at a depth already cut there (a deeper start would drop into
//! material: a chain's entry, at the plunge feed, belongs to linking). Where none does, the tool
//! travels along the pieces cut so far to the nearest node where one can be entered, when that
//! way is short enough to beat a retract ([`JOIN_PER_DEPTH`]); the next level continues the same
//! chain. A chain ends where no cut piece leads to an uncut one (another part of the axis, not
//! connected to it), where the way is longer than a retract is worth, or where a way down is
//! steeper than the tool may ramp. Nothing is left out: every piece is cut by exactly one chain.

use super::EPS;
use super::Want;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::BinaryHeap;

/// How many millimetres of travel along a cut groove, at the cut feed, a millimetre of the
/// feed moves of a retract is worth: a retract lifts the tool out of the groove and plunges it
/// back at the plunge feed, a third of the cut feed in the corpus' jobs (200 and 600 mm/min).
/// The strategy does not see the operation's feeds; at this ratio the corpus' V-carvings are
/// fastest (22, 31 in one pass and in passes; ratios 2 and 4 lose on one of them each). The
/// rapids of a retract are not counted: they are fast, and favour no join.
pub(super) const JOIN_PER_DEPTH: f64 = 3.0;

/// The rapid descent of linking stops this far (mm) above the material; the rest is a plunge
/// (`pathcraft_linking::RAPID_STANDOFF`, which this layer cannot name).
const STANDOFF: f64 = 1.0;

/// Points closer than this (mm) are one node of the axis graph.
const SAME: f64 = 1e-9;

/// A piece of the axis between two nodes, its wanted depth linear between them, crossing no
/// level.
#[derive(Debug, Clone, Copy)]
struct Piece {
    a: usize,
    b: usize,
    ha: f64,
    hb: f64,
    len: f64,
}

impl Piece {
    fn other(&self, n: usize) -> usize {
        if n == self.a { self.b } else { self.a }
    }
    fn h_at(&self, n: usize) -> f64 {
        if n == self.a { self.ha } else { self.hb }
    }
}

/// The axis graph of one region's trails.
struct Graph {
    points: Vec<Vec2>,
    pieces: Vec<Piece>,
    at: Vec<Vec<usize>>,
}

impl Graph {
    fn new(trails: &[Vec<Want>], cuts: &[f64]) -> Graph {
        let mut g = Graph {
            points: Vec::new(),
            pieces: Vec::new(),
            at: Vec::new(),
        };
        let mut index: BTreeMap<(i64, i64), usize> = BTreeMap::new();
        let mut node = |g: &mut Graph, p: Vec2| -> usize {
            let key = ((p.x / SAME).round() as i64, (p.y / SAME).round() as i64);
            *index.entry(key).or_insert_with(|| {
                g.points.push(p);
                g.at.push(Vec::new());
                g.points.len() - 1
            })
        };
        for trail in trails {
            for w in trail.windows(2) {
                let (Some(u), Some(v)) = (w.first(), w.get(1)) else {
                    continue;
                };
                // The move split where the wanted depth crosses a level (or the top).
                let mut stops: Vec<f64> = cuts
                    .iter()
                    .filter_map(|&c| {
                        let (du, dv) = (u.h - c, v.h - c);
                        ((du < 0.0) != (dv < 0.0) && du != dv)
                            .then(|| du / (du - dv))
                            .filter(|s| *s > 0.0 && *s < 1.0)
                    })
                    .collect();
                stops.push(0.0);
                stops.push(1.0);
                stops.sort_by(f64::total_cmp);
                stops.dedup();
                let at = |s: f64| {
                    if s == 0.0 {
                        (u.p, u.h)
                    } else if s == 1.0 {
                        (v.p, v.h)
                    } else {
                        (u.p + (v.p - u.p) * s, u.h + (v.h - u.h) * s)
                    }
                };
                for pair in stops.windows(2) {
                    let (Some(&s0), Some(&s1)) = (pair.first(), pair.get(1)) else {
                        continue;
                    };
                    let ((p0, h0), (p1, h1)) = (at(s0), at(s1));
                    let (a, b) = (node(&mut g, p0), node(&mut g, p1));
                    if a == b {
                        continue;
                    }
                    let k = g.pieces.len();
                    g.pieces.push(Piece {
                        a,
                        b,
                        ha: h0,
                        hb: h1,
                        len: (p1 - p0).length(),
                    });
                    for n in [a, b] {
                        if let Some(list) = g.at.get_mut(n) {
                            list.push(k);
                        }
                    }
                }
            }
        }
        g
    }
}

/// An entry of the search queue: the way so far and the node it reaches.
#[derive(PartialEq)]
struct Reach(f64, usize);

impl Eq for Reach {}

impl Ord for Reach {
    fn cmp(&self, other: &Self) -> Ordering {
        // The shortest first (a max-heap), then the lowest node.
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

impl PartialOrd for Reach {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The walk's state: what is cut, how deep each node is cut, and the chain being built.
struct Walk<'a> {
    g: &'a Graph,
    levels: &'a [f64],
    top: f64,
    /// The level each piece was last cut at.
    cut: Vec<Option<usize>>,
    /// The depth each node is cut to (none: not yet).
    reached: Vec<Option<f64>>,
    /// Tip positions of the chain being built; the node and depth the tool stands at.
    chain: Vec<Vec3>,
    here: Option<(usize, f64)>,
    out: Vec<Vec<Vec3>>,
    /// How many pieces the level being walked still wants.
    left: usize,
    may_descend: &'a dyn Fn(Vec3, Vec3) -> bool,
}

impl Walk<'_> {
    fn level(&self, j: usize) -> f64 {
        self.levels.get(j).copied().unwrap_or(0.0)
    }
    /// The level before `j`'s depth (0 for the first).
    fn above(&self, j: usize) -> f64 {
        j.checked_sub(1).map_or(0.0, |i| self.level(i))
    }
    /// Whether level `j` cuts piece `k`: its wanted depth is below the level before.
    fn wants(&self, k: usize, j: usize) -> bool {
        let Some(p) = self.g.pieces.get(k) else {
            return false;
        };
        p.ha.max(p.hb) > self.above(j) + EPS && self.cut.get(k).copied().flatten() != Some(j)
    }
    fn reached(&self, n: usize) -> Option<f64> {
        self.reached.get(n).copied().flatten()
    }
    fn tip(&self, n: usize, depth: f64) -> Vec3 {
        let p = self.g.points.get(n).copied().unwrap_or(Vec2::new(0.0, 0.0));
        Vec3::new(p.x, p.y, self.top - depth)
    }
    /// Moves the tool at its node to `depth`: up freely, down only within the depth cut there
    /// and as steep as it may descend. Whether it could.
    fn go_to(&mut self, depth: f64) -> bool {
        let Some((n, d)) = self.here else {
            return false;
        };
        if (d - depth).abs() <= EPS {
            return true;
        }
        if depth > d {
            let cut = self.reached(n).unwrap_or(0.0);
            if depth > cut + EPS || !(self.may_descend)(self.tip(n, d), self.tip(n, depth)) {
                return false;
            }
        }
        self.chain.push(self.tip(n, depth));
        self.here = Some((n, depth));
        true
    }
    /// Whether the tool at its node can start cutting piece `k` at level `j` there.
    fn enters(&self, k: usize, j: usize) -> bool {
        let (Some((n, d)), Some(p)) = (self.here, self.g.pieces.get(k)) else {
            return false;
        };
        let target = p.h_at(n).min(self.level(j));
        target <= d + EPS
            || target <= self.reached(n).unwrap_or(0.0) + EPS && {
                (self.may_descend)(self.tip(n, d), self.tip(n, target))
            }
    }
    /// Moves along piece `k` to its other end at depth min(h, `level`) (both ends).
    fn along(&mut self, k: usize, level: f64) -> bool {
        let (Some((n, _)), Some(p)) = (self.here, self.g.pieces.get(k).copied()) else {
            return false;
        };
        if !self.go_to(p.h_at(n).min(level)) {
            return false;
        }
        let m = p.other(n);
        let depth = p.h_at(m).min(level);
        let from = self.tip(n, p.h_at(n).min(level));
        let to = self.tip(m, depth);
        if to.z < from.z && !(self.may_descend)(from, to) {
            return false;
        }
        self.chain.push(to);
        self.here = Some((m, depth));
        true
    }
    /// Cuts piece `k` at level `j` from the tool's node.
    fn cut_piece(&mut self, k: usize, j: usize) {
        let level = self.level(j);
        let Some(p) = self.g.pieces.get(k).copied() else {
            return;
        };
        // `enters` held: the way down at the node stays in cut material, or there is none. The
        // piece itself is cut whatever its slope: a centre line steeper than the tool may ramp
        // is the plan's error (`check_descent`), as in a chain of its own.
        if let Some((n, _)) = self.here {
            let start = p.h_at(n).min(level);
            self.go_to(start);
            let m = p.other(n);
            let depth = p.h_at(m).min(level);
            self.chain.push(self.tip(m, depth));
            self.here = Some((m, depth));
        }
        self.left = self.left.saturating_sub(1);
        if let Some(c) = self.cut.get_mut(k) {
            *c = Some(j);
        }
        for n in [p.a, p.b] {
            let d = p.h_at(n).min(level).max(0.0);
            if let Some(r) = self.reached.get_mut(n) {
                *r = Some(r.map_or(d, |r: f64| r.max(d)));
            }
        }
    }
    fn close(&mut self) {
        let chain = std::mem::take(&mut self.chain);
        if !chain.is_empty() {
            self.out.push(chain);
        }
        self.here = None;
    }
    /// The way through the pieces cut so far from the tool's node to the nearest node where an
    /// uncut piece of level `j` can be entered: the pieces in order.
    fn way(&self, j: usize) -> Option<Vec<usize>> {
        let (start, _) = self.here?;
        let n = self.g.points.len();
        let mut dist = vec![f64::INFINITY; n];
        let mut via: Vec<Option<usize>> = vec![None; n];
        *dist.get_mut(start)? = 0.0;
        let mut queue = BinaryHeap::new();
        queue.push(Reach(0.0, start));
        while let Some(Reach(d, u)) = queue.pop() {
            if d > dist.get(u).copied().unwrap_or(f64::INFINITY) {
                continue;
            }
            if u != start && self.enterable_at(u, j) {
                let mut ks = Vec::new();
                let mut at = u;
                while let Some(k) = via.get(at).copied().flatten() {
                    ks.push(k);
                    at = self.g.pieces.get(k)?.other(at);
                }
                ks.reverse();
                return Some(ks);
            }
            for &k in self.g.at.get(u)? {
                if self.cut.get(k).copied().flatten().is_none() {
                    continue;
                }
                let p = self.g.pieces.get(k)?;
                let v = p.other(u);
                let nd = d + p.len;
                if nd < dist.get(v).copied().unwrap_or(f64::INFINITY) {
                    *dist.get_mut(v)? = nd;
                    *via.get_mut(v)? = Some(k);
                    queue.push(Reach(nd, v));
                }
            }
        }
        None
    }
    /// Whether some uncut piece of level `j` at node `n` starts no deeper than `n` is cut.
    fn enterable_at(&self, n: usize, j: usize) -> bool {
        let cut = self.reached(n).unwrap_or(0.0);
        self.g.at.get(n).is_some_and(|ks| {
            ks.iter().any(|&k| {
                self.wants(k, j)
                    && self
                        .g
                        .pieces
                        .get(k)
                        .is_some_and(|p| p.h_at(n).min(self.level(j)) <= cut + EPS)
            })
        })
    }
    /// Travels along cut pieces `ks` from the tool's node, each at the depth it was cut to.
    /// Whether it could (a way down too steep stops it; the chain then ends there).
    fn travel(&mut self, ks: &[usize]) -> bool {
        for &k in ks {
            let Some(level) = self.cut.get(k).copied().flatten().map(|c| self.level(c)) else {
                return false;
            };
            if !self.along(k, level) {
                return false;
            }
        }
        true
    }
    /// Whether travelling along cut pieces `ks` beats leaving the carving (module docs): their
    /// length at most [`JOIN_PER_DEPTH`] times the feed moves a retract would take instead, out
    /// of the groove where the tool stands and down into it where the level goes on, plus the
    /// rapid standoff.
    fn worth(&self, ks: &[usize]) -> bool {
        let Some((start, out)) = self.here else {
            return false;
        };
        let mut len = 0.0;
        let mut at = start;
        for &k in ks {
            let Some(p) = self.g.pieces.get(k) else {
                return false;
            };
            len += p.len;
            at = p.other(at);
        }
        let down = self.reached(at).unwrap_or(0.0);
        len <= JOIN_PER_DEPTH * (out.max(0.0) + STANDOFF + down.max(0.0))
    }
    /// Whether the stretch that starts with piece `k` at node `n` (through the nodes where it is
    /// the only way on) leads on to further uncut pieces of level `j`: false for a dead end.
    fn leads_on(&self, k: usize, n: usize, j: usize) -> bool {
        let (mut at, mut via) = (n, k);
        for _ in 0..self.g.pieces.len() {
            let Some(p) = self.g.pieces.get(via) else {
                return false;
            };
            at = p.other(at);
            let next: Vec<usize> = self
                .g
                .at
                .get(at)
                .map(|ks| {
                    ks.iter()
                        .copied()
                        .filter(|&q| q != via && self.wants(q, j))
                        .collect()
                })
                .unwrap_or_default();
            match next.as_slice() {
                [] => return false,
                [only] => via = *only,
                _ => return true,
            }
        }
        true
    }
    /// The uncut pieces of level `j` at node `n`.
    fn uncut_at(&self, n: usize, j: usize) -> usize {
        self.g
            .at
            .get(n)
            .map_or(0, |ks| ks.iter().filter(|&&k| self.wants(k, j)).count())
    }
}

/// The chains (tip positions, top − depth) that cut `trails` (each of at least two points)
/// level by level down to `levels` (increasing depths), joined through the grooves already cut
/// (module docs). `may_descend` says whether the tool may move from one point down to another.
pub(super) fn chains(
    trails: &[Vec<Want>],
    levels: &[f64],
    top: f64,
    may_descend: &dyn Fn(Vec3, Vec3) -> bool,
) -> Vec<Vec<Vec3>> {
    let mut cuts = vec![0.0];
    cuts.extend_from_slice(levels);
    let g = Graph::new(trails, &cuts);
    let mut w = Walk {
        g: &g,
        levels,
        top,
        cut: vec![None; g.pieces.len()],
        reached: vec![None; g.points.len()],
        chain: Vec::new(),
        here: None,
        out: Vec::new(),
        left: 0,
        may_descend,
    };
    for j in 0..levels.len() {
        w.left = (0..g.pieces.len()).filter(|&k| w.wants(k, j)).count();
        // Every piece is cut once per level that wants it; each round cuts one or ends the
        // chain, so the rounds are bounded. Whatever the rounds leave is cut below.
        let mut rounds = round_limit(g.pieces.len());
        while rounds > 0 {
            rounds -= 1;
            if w.left == 0 {
                break;
            }
            if w.here.is_none() {
                // A new chain: at a node with an odd number of uncut pieces, the shallowest.
                let level = w.level(j);
                let start = (0..g.points.len())
                    .filter(|&n| w.uncut_at(n, j) > 0)
                    .min_by(|&x, &y| {
                        let key = |n: usize| {
                            let odd = w.uncut_at(n, j) % 2 == 1;
                            let depth =
                                g.at.get(n)
                                    .and_then(|ks| {
                                        ks.iter()
                                            .filter(|&&k| w.wants(k, j))
                                            .filter_map(|&k| g.pieces.get(k))
                                            .map(|p| p.h_at(n).min(level))
                                            .min_by(f64::total_cmp)
                                    })
                                    .unwrap_or(0.0);
                            (!odd, depth)
                        };
                        let (kx, ky) = (key(x), key(y));
                        kx.0.cmp(&ky.0).then(kx.1.total_cmp(&ky.1)).then(x.cmp(&y))
                    });
                let Some(n) = start else { break };
                let depth =
                    g.at.get(n)
                        .and_then(|ks| {
                            ks.iter()
                                .filter(|&&k| w.wants(k, j))
                                .filter_map(|&k| g.pieces.get(k))
                                .map(|p| p.h_at(n).min(level))
                                .min_by(f64::total_cmp)
                        })
                        .unwrap_or(0.0);
                w.chain.push(w.tip(n, depth));
                w.here = Some((n, depth));
            }
            // Along uncut pieces while one can be entered.
            // Each round cuts a piece the level wants, which it then no longer wants: bounded.
            while let Some((n, _)) = w.here {
                // A stretch that ends in a dead end (a corner's branch) first, so that the way
                // back from it is short and the stretches leading on are cut last.
                let next = g.at.get(n).and_then(|ks| {
                    let open: Vec<usize> = ks
                        .iter()
                        .copied()
                        .filter(|&k| w.wants(k, j) && w.enters(k, j))
                        .collect();
                    match open.as_slice() {
                        [only] => Some(*only),
                        _ => open
                            .iter()
                            .copied()
                            .min_by_key(|&k| (w.leads_on(k, n, j), k)),
                    }
                });
                match next {
                    Some(k) => w.cut_piece(k, j),
                    None => break,
                }
            }
            if w.left == 0 {
                break;
            }
            // To the nearest place where the level goes on, through the grooves.
            let joined = match w.way(j) {
                Some(ks) => w.worth(&ks) && w.travel(&ks),
                None => false,
            };
            if !joined {
                w.close();
            }
        }
        // Never expected (each round makes progress), but nothing is dropped (rule 2): a piece
        // the rounds left is cut as a chain of its own, at min(h, level) as without joins.
        if w.left > 0 {
            w.close();
            let level = w.level(j);
            for k in 0..g.pieces.len() {
                if !w.wants(k, j) {
                    continue;
                }
                let Some(p) = g.pieces.get(k).copied() else {
                    continue;
                };
                w.chain.push(w.tip(p.a, p.ha.min(level)));
                w.here = Some((p.a, p.ha.min(level)));
                w.cut_piece(k, j);
                w.close();
            }
        }
    }
    w.close();
    w.out
}

#[cfg(test)]
thread_local! {
    /// Tests: a smaller bound on the rounds of a level, to show that what they leave is cut.
    pub(super) static ROUNDS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The rounds a level's walk may take over `pieces` pieces.
fn round_limit(pieces: usize) -> usize {
    #[cfg(test)]
    if let Some(n) = ROUNDS.with(std::cell::Cell::get) {
        return n;
    }
    pieces.saturating_mul(2).saturating_add(2)
}
