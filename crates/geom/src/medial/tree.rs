//! A tree of boxes over the boundary elements, for the question every point of the axis is
//! checked with: which element is nearest, if any is nearer than a bound.
//!
//! Source: the bounding volume hierarchy built by splitting at the median of the box centres
//! along the longer axis, searched nearest box first with the best distance so far as the
//! bound (e.g. C. Ericson, "Real-Time Collision Detection", Morgan Kaufmann 2005, ch. 6).

use crate::Aabb2;
use crate::Vec2;

/// Elements in a leaf.
const LEAF: usize = 4;

struct Node {
    bbox: Aabb2,
    /// A leaf's items `items[lo..hi]`, or an inner node's two children.
    lo: u32,
    hi: u32,
    leaf: bool,
}

pub(super) struct Tree {
    nodes: Vec<Node>,
    items: Vec<u32>,
}

fn gap(bb: &Aabb2, x: Vec2) -> f64 {
    let dx = (bb.min.x - x.x).max(x.x - bb.max.x).max(0.0);
    let dy = (bb.min.y - x.y).max(x.y - bb.max.y).max(0.0);
    Vec2::new(dx, dy).length()
}

/// Whether two boxes share a point.
pub(super) fn meet(a: &Aabb2, b: &Aabb2) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

impl Tree {
    pub fn new(boxes: &[Aabb2]) -> Tree {
        let mut tree = Tree {
            nodes: Vec::new(),
            items: (0..boxes.len() as u32).collect(),
        };
        if boxes.is_empty() {
            return tree;
        }
        let around = |items: &[u32]| {
            let mut it = items.iter().filter_map(|&i| boxes.get(i as usize));
            let first = it.next().copied().unwrap_or(Aabb2 {
                min: Vec2::ZERO,
                max: Vec2::ZERO,
            });
            it.fold(first, |b, o| b.union(*o))
        };
        // Ranges still to build, with the node that stands for each; halving bounds the depth.
        tree.nodes.push(Node {
            bbox: around(&tree.items),
            lo: 0,
            hi: boxes.len() as u32,
            leaf: true,
        });
        let mut todo = vec![0usize];
        while let Some(n) = todo.pop() {
            let Some(node) = tree.nodes.get(n) else {
                continue;
            };
            let (lo, hi) = (node.lo as usize, node.hi as usize);
            if hi - lo <= LEAF {
                continue;
            }
            let size = node.bbox.size();
            let key = |i: u32| {
                let b = boxes.get(i as usize).copied().unwrap_or(node.bbox);
                if size.x >= size.y {
                    b.min.x + b.max.x
                } else {
                    b.min.y + b.max.y
                }
            };
            let Some(range) = tree.items.get_mut(lo..hi) else {
                continue;
            };
            range.sort_by(|&a, &b| key(a).total_cmp(&key(b)).then(a.cmp(&b)));
            let mid = lo + (hi - lo) / 2;
            let kids = tree.nodes.len();
            for (a, b) in [(lo, mid), (mid, hi)] {
                let bbox = around(tree.items.get(a..b).unwrap_or(&[]));
                tree.nodes.push(Node {
                    bbox,
                    lo: a as u32,
                    hi: b as u32,
                    leaf: true,
                });
            }
            if let Some(node) = tree.nodes.get_mut(n) {
                node.leaf = false;
                node.lo = kids as u32;
                node.hi = kids as u32 + 1;
            }
            todo.push(kids);
            todo.push(kids + 1);
        }
        tree
    }

    /// The item nearest to `x` among those nearer than `bound`, by `dist` (which is never
    /// less than the distance to the item's box): the item and its distance. Of equally near
    /// items the first met wins; the order is fixed by the tree.
    pub fn nearest(
        &self,
        x: Vec2,
        bound: f64,
        mut dist: impl FnMut(u32) -> f64,
    ) -> Option<(u32, f64)> {
        let mut best: Option<(u32, f64)> = None;
        let mut stack: Vec<u32> = vec![0];
        while let Some(n) = stack.pop() {
            let Some(node) = self.nodes.get(n as usize) else {
                continue;
            };
            let limit = best.map_or(bound, |b| b.1);
            if gap(&node.bbox, x) >= limit {
                continue;
            }
            if node.leaf {
                for &i in self
                    .items
                    .get(node.lo as usize..node.hi as usize)
                    .unwrap_or(&[])
                {
                    let d = dist(i);
                    if d < best.map_or(bound, |b| b.1) {
                        best = Some((i, d));
                    }
                }
            } else {
                // The nearer child last, so that it is searched first.
                let g = |k: u32| {
                    self.nodes
                        .get(k as usize)
                        .map_or(f64::INFINITY, |c| gap(&c.bbox, x))
                };
                if g(node.lo) <= g(node.hi) {
                    stack.extend([node.hi, node.lo]);
                } else {
                    stack.extend([node.lo, node.hi]);
                }
            }
        }
        best
    }

    /// Calls `visit` with the items of every leaf whose box meets `bb` (so with every item
    /// whose own box meets it, and some others), until it returns false.
    pub fn meeting(&self, bb: &Aabb2, mut visit: impl FnMut(u32) -> bool) {
        let mut stack: Vec<u32> = vec![0];
        while let Some(n) = stack.pop() {
            let Some(node) = self.nodes.get(n as usize) else {
                continue;
            };
            if !meet(&node.bbox, bb) {
                continue;
            }
            if node.leaf {
                for &i in self
                    .items
                    .get(node.lo as usize..node.hi as usize)
                    .unwrap_or(&[])
                {
                    if !visit(i) {
                        return;
                    }
                }
            } else {
                stack.extend([node.hi, node.lo]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_agrees_with_a_scan() {
        let mut seed = 0x1234_5678_9abc_def1_u64;
        let mut unit = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let pts: Vec<Vec2> = (0..500)
            .map(|_| Vec2::new(unit() * 100.0, unit() * 40.0))
            .collect();
        let boxes: Vec<Aabb2> = pts.iter().map(|&p| Aabb2 { min: p, max: p }).collect();
        let tree = Tree::new(&boxes);
        for _ in 0..300 {
            let x = Vec2::new(unit() * 120.0 - 10.0, unit() * 60.0 - 10.0);
            let bound = unit() * 20.0;
            let got = tree.nearest(x, bound, |i| (pts[i as usize] - x).length());
            let want = pts
                .iter()
                .map(|&p| (p - x).length())
                .fold(f64::INFINITY, f64::min);
            match got {
                Some((i, d)) => {
                    assert!(d == want && d < bound && (pts[i as usize] - x).length() == d)
                }
                None => assert!(want >= bound),
            }
        }
        assert!(Tree::new(&[]).nearest(Vec2::ZERO, 1.0, |_| 0.0).is_none());
        // Every item whose box meets the query's is visited, until the visitor stops.
        for _ in 0..100 {
            let min = Vec2::new(unit() * 100.0, unit() * 40.0);
            let bb = Aabb2 {
                min,
                max: min + Vec2::new(unit() * 30.0, unit() * 30.0),
            };
            let mut seen = vec![false; pts.len()];
            tree.meeting(&bb, |i| {
                seen[i as usize] = true;
                true
            });
            for (i, b) in boxes.iter().enumerate() {
                assert!(seen[i] || !meet(b, &bb));
            }
            let mut calls = 0;
            tree.meeting(&bb, |_| {
                calls += 1;
                false
            });
            assert!(calls <= 1);
        }
        Tree::new(&[]).meeting(&boxes[0], |_| panic!("no items"));
    }
}
