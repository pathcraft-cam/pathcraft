//! The order of a rest pocket's pieces: each piece cut down through its levels before the tool
//! moves on to the next, wherever that meets the same material as level order.
//!
//! Source: topological sorting of a precedence graph by depth-first search (T. H. Cormen, C. E.
//! Leiserson, R. L. Rivest, C. Stein, "Introduction to Algorithms", 3rd ed., MIT Press 2009,
//! §22.4); the precedence is the footprint overlap of the pieces' tool sweeps.
//!
//! A piece is one connected tool-centre area of one level (`leftover::Level::pieces`); its passes
//! keep the tool centre inside it, so its sweep lies in its footprint, the piece grown by the
//! tool radius r. A tool removes everything above its tip within its radius, so what a piece at
//! a lower level meets depends only on the higher-level pieces whose footprints meet its own
//! (their centre areas closer than 2r). Level order cuts all of those first. So does any order
//! in which every such pair comes higher piece first, and the material each piece meets, the
//! material it leaves and the entries' material tops (measured against the higher levels'
//! leftover within the tool's reach) are then those of level order.
//!
//! The pieces form a forest: a piece's parent is the one piece of the level above whose footprint
//! meets its own (the piece that contains it where the leftover shrinks with depth, or the one it
//! grows out of where it widens). A depth-first walk cuts every piece after its ancestors, so it
//! keeps the precedence when every higher piece whose footprint meets a piece's is one of its
//! ancestors. Where that fails the grouping is ambiguous: two pieces of a level merge into one
//! below (it has two parents), a piece meets one of another branch, or it meets a piece of an
//! earlier level but none of the level just above. Then the walk falls back to level order at
//! that level: everything above it is cut first (a barrier), and the level's pieces start new
//! trees. Pieces that split below are children of the same parent, which is safe.
//!
//! Between independent trees (and between siblings) the walk takes the piece whose first pass
//! starts nearest to where the tool is, which shortens the rapids and changes nothing cut.

use pathcraft_geom::Vec2;

/// The most pieces of one region whose order is worked out; above it the pieces stay in level
/// order (the same cut, more retracts), which bounds the pairwise footprint tests.
pub const MAX_PIECES: usize = 10_000;

/// The order of what one region's pieces are cut in.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    /// The pieces' indices in cutting order.
    pub order: Vec<usize>,
    /// The levels where the walk fell back to level order (the level index of each barrier).
    pub barriers: Vec<usize>,
}

/// The cutting order of pieces given in level order: `level[i]` is piece i's level (never
/// decreasing), `start[i]` and `end[i]` where its passes start and end (`None` for a piece with
/// none), and `meets(i, j)` with j < i at a higher level whether their footprints meet.
pub fn depth_first<E>(
    level: &[usize],
    start: &[Option<Vec2>],
    end: &[Option<Vec2>],
    meets: &mut dyn FnMut(usize, usize) -> Result<bool, E>,
) -> Result<Order, E> {
    let n = level.len();
    if n > MAX_PIECES
        || start.len() != n
        || end.len() != n
        || level.windows(2).any(|w| w.first() > w.get(1))
    {
        return Ok(Order {
            order: (0..n).collect(),
            barriers: Vec::new(),
        });
    }
    let mut parent: Vec<Option<usize>> = vec![None; n];
    // The first piece of each segment (pieces between two barriers).
    let mut segments = vec![0usize];
    let mut barriers = Vec::new();
    let mut seg = 0usize;
    let mut a = 0usize;
    while let Some(&k) = level.get(a) {
        let b = (a..n).find(|&i| level.get(i) != Some(&k)).unwrap_or(n);
        let mut found = Vec::with_capacity(b - a);
        let mut ok = true;
        for p in a..b {
            let mut met = Vec::new();
            for q in seg..a {
                if meets(p, q)? {
                    met.push(q);
                }
            }
            let mut above = met
                .iter()
                .copied()
                .filter(|&q| level.get(q).map(|l| l + 1) == Some(k));
            let up = above.next();
            if above.next().is_some() {
                // Two parents: pieces merge below (ambiguous).
                ok = false;
                break;
            }
            // Every higher piece it meets must be an ancestor (bounded by the level count).
            let mut ancestors = Vec::new();
            let mut at = up;
            while let Some(q) = at {
                if ancestors.len() > n {
                    break;
                }
                ancestors.push(q);
                at = parent.get(q).copied().flatten();
            }
            if met.iter().any(|q| !ancestors.contains(q)) {
                ok = false;
                break;
            }
            found.push(up);
        }
        if ok {
            for (p, up) in (a..b).zip(found) {
                if let Some(slot) = parent.get_mut(p) {
                    *slot = up;
                }
            }
        } else if a > seg {
            // Level order here: everything above is cut first, the level starts new trees.
            seg = a;
            segments.push(a);
            barriers.push(k);
        }
        a = b;
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (p, up) in parent.iter().enumerate() {
        if let Some(c) = up.and_then(|q| children.get_mut(q)) {
            c.push(p);
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut pos: Option<Vec2> = None;
    for (s, &first) in segments.iter().enumerate() {
        let last = segments.get(s + 1).copied().unwrap_or(n);
        let roots: Vec<usize> = (first..last)
            .filter(|&p| parent.get(p).copied().flatten().is_none())
            .collect();
        let mut frames = vec![roots];
        while let Some(top) = frames.last_mut() {
            let Some(i) = nearest(top, pos, start) else {
                frames.pop();
                continue;
            };
            let p = top.remove(i);
            order.push(p);
            if let Some(e) = end.get(p).copied().flatten() {
                pos = Some(e);
            }
            frames.push(children.get_mut(p).map(std::mem::take).unwrap_or_default());
        }
    }
    Ok(Order { order, barriers })
}

/// The position in `among` of the piece whose passes start nearest to `pos` (the first one
/// without a position to measure from); `None` when `among` is empty.
fn nearest(among: &[usize], pos: Option<Vec2>, start: &[Option<Vec2>]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, &p) in among.iter().enumerate() {
        let d = match (pos, start.get(p).copied().flatten()) {
            (Some(a), Some(b)) => (b - a).length(),
            _ => f64::INFINITY,
        };
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(level: &[usize], meets: &[(usize, usize)]) -> Order {
        let n = level.len();
        let pts: Vec<Option<Vec2>> = (0..n).map(|i| Some(Vec2::new(i as f64, 0.0))).collect();
        depth_first::<()>(level, &pts, &pts, &mut |p, q| Ok(meets.contains(&(p, q)))).unwrap()
    }

    /// Two columns of three levels each, apart: each is cut to its bottom before the other.
    #[test]
    fn two_apart_columns_are_cut_one_after_the_other() {
        // Pieces 0, 1 at level 0; 2, 3 at level 1; 4, 5 at level 2.
        let o = run(
            &[0, 0, 1, 1, 2, 2],
            &[(2, 0), (3, 1), (4, 2), (4, 0), (5, 3), (5, 1)],
        );
        assert_eq!(o.order, vec![0, 2, 4, 1, 3, 5]);
        assert!(o.barriers.is_empty());
    }

    /// A piece that splits in two below: both halves follow their parent, each to its bottom.
    #[test]
    fn a_split_keeps_both_halves_under_their_parent() {
        // 0 at level 0 splits into 1 and 2 at level 1; 3 under 1, 4 under 2 at level 2.
        let o = run(
            &[0, 1, 1, 2, 2],
            &[(1, 0), (2, 0), (3, 1), (3, 0), (4, 2), (4, 0)],
        );
        assert_eq!(o.order, vec![0, 1, 3, 2, 4]);
        assert!(o.barriers.is_empty());
    }

    /// Two pieces that merge into one below: the merged piece needs both, so the walk falls
    /// back to level order there (a barrier), never cutting it before either parent.
    #[test]
    fn a_merge_falls_back_to_level_order() {
        // 0 and 1 at level 0, 2 at level 1 meets both, 3 at level 2 under 2.
        let o = run(&[0, 0, 1, 2], &[(2, 0), (2, 1), (3, 2), (3, 0), (3, 1)]);
        assert_eq!(o.barriers, vec![1]);
        let at = |p: usize| o.order.iter().position(|&x| x == p).unwrap();
        assert!(at(2) > at(0) && at(2) > at(1));
        assert!(at(3) > at(2));
    }

    /// A piece that meets a higher piece of another branch falls back to level order too.
    #[test]
    fn meeting_another_branch_falls_back_to_level_order() {
        // 0, 1 at level 0; 2 under 0 at level 1; 3 at level 2 under 2 but also meets 1.
        let o = run(&[0, 0, 1, 2], &[(2, 0), (3, 2), (3, 0), (3, 1)]);
        assert_eq!(o.barriers, vec![2]);
        let at = |p: usize| o.order.iter().position(|&x| x == p).unwrap();
        assert!(at(3) > at(1));
    }

    /// Every pair whose footprints meet comes higher piece first, whatever the forest.
    #[test]
    fn every_meeting_pair_is_cut_higher_first() {
        let level = [0, 0, 0, 1, 1, 1, 2, 2, 3, 3, 3];
        let meets = [
            (3, 0),
            (4, 1),
            (5, 1),
            (6, 3),
            (6, 0),
            (7, 5),
            (7, 2),
            (8, 6),
            (9, 7),
            (10, 7),
        ];
        let o = run(&level, &meets);
        let mut sorted = o.order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..level.len()).collect::<Vec<_>>());
        let at = |p: usize| o.order.iter().position(|&x| x == p).unwrap();
        for &(p, q) in &meets {
            assert!(at(q) < at(p), "{q} before {p} in {:?}", o.order);
        }
    }

    /// Pieces out of level order or over the cap keep the given order.
    #[test]
    fn unsorted_or_too_many_pieces_keep_their_order() {
        let o = run(&[1, 0], &[]);
        assert_eq!(o.order, vec![0, 1]);
        let n = MAX_PIECES + 1;
        let level = vec![0; n];
        let pts = vec![None; n];
        let o = depth_first::<()>(&level, &pts, &pts, &mut |_, _| Ok(true)).unwrap();
        assert_eq!(o.order, (0..n).collect::<Vec<_>>());
    }
}
