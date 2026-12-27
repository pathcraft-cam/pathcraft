//! Whether a declared region's polygon (D141) crosses itself.
//!
//! Source: segment intersection by orientation tests (Cormen, Leiserson, Rivest and Stein,
//! *Introduction to Algorithms*, 3rd ed., §33.1), with the segments visited in order of their
//! smallest x so that only pairs whose x ranges overlap are tested (the sweep order of §33.2,
//! without its balanced tree).

/// The first pair of edges `(a, b)` (an edge is named by its first point, `a < b`) that meet
/// anywhere but at the point two neighbouring edges share, or `None` for a simple polygon. Edges
/// that touch, overlap or fold back on each other count as meeting, and so does a point
/// repeated anywhere in the polygon. The polygon is closed implicitly; its points are finite.
pub(super) fn crossing(p: &[[f64; 2]]) -> Option<(usize, usize)> {
    let n = p.len();
    let edge =
        |i: usize| -> Option<([f64; 2], [f64; 2])> { Some((*p.get(i)?, *p.get((i + 1) % n)?)) };
    let mut order: Vec<(f64, f64, usize)> = (0..n)
        .filter_map(|i| {
            let (a, b) = edge(i)?;
            Some((a[0].min(b[0]), a[0].max(b[0]), i))
        })
        .collect();
    order.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.2.cmp(&y.2)));
    for (k, &(_, hi, i)) in order.iter().enumerate() {
        let Some((a, b)) = edge(i) else { continue };
        for &(lo2, _, j) in order.iter().skip(k + 1) {
            if lo2 > hi {
                break;
            }
            let Some((c, d)) = edge(j) else { continue };
            let next = (i + 1) % n == j || (j + 1) % n == i;
            let meet = if next {
                // Neighbours share one point; they meet elsewhere only by folding back
                // along one line.
                let (shared, u, v) = if (i + 1) % n == j {
                    (b, a, d)
                } else {
                    (a, b, c)
                };
                n == 2 || folds_back(shared, u, v)
            } else {
                segments_meet(a, b, c, d)
            };
            if meet {
                return Some((i.min(j), i.max(j)));
            }
        }
    }
    None
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether `c` lies on the segment `ab`, given that the three are collinear.
fn on_segment(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    a[0].min(b[0]) <= c[0]
        && c[0] <= a[0].max(b[0])
        && a[1].min(b[1]) <= c[1]
        && c[1] <= a[1].max(b[1])
}

fn segments_meet(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let (d1, d2) = (orient(c, d, a), orient(c, d, b));
    let (d3, d4) = (orient(a, b, c), orient(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    (d1 == 0.0 && on_segment(c, d, a))
        || (d2 == 0.0 && on_segment(c, d, b))
        || (d3 == 0.0 && on_segment(a, b, c))
        || (d4 == 0.0 && on_segment(a, b, d))
}

/// Whether the edges `shared`→`u` and `shared`→`v` overlap beyond `shared`: both lie on one
/// line on the same side of it, or one of them has no length.
fn folds_back(shared: [f64; 2], u: [f64; 2], v: [f64; 2]) -> bool {
    if u == shared || v == shared {
        return true;
    }
    let du = [u[0] - shared[0], u[1] - shared[1]];
    let dv = [v[0] - shared[0], v[1] - shared[1]];
    du[0] * dv[1] - du[1] * dv[0] == 0.0 && du[0] * dv[0] + du[1] * dv[1] > 0.0
}

#[cfg(test)]
mod tests {
    use super::crossing;

    #[test]
    fn a_square_and_a_concave_cross_are_simple() {
        assert_eq!(
            crossing(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
            None
        );
        // A concave cross, with collinear points along two of its edges.
        let cross = [
            [1.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [3.0, 1.0],
            [3.0, 2.0],
            [2.0, 2.0],
            [2.0, 3.0],
            [1.0, 3.0],
            [1.0, 2.0],
            [0.0, 2.0],
            [0.0, 1.5],
            [0.0, 1.0],
            [1.0, 1.0],
        ];
        assert_eq!(crossing(&cross), None);
    }

    #[test]
    fn a_bow_tie_a_fold_and_a_touch_cross() {
        // Edges 0 (from point 0) and 2 cross.
        assert_eq!(
            crossing(&[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]),
            Some((0, 2))
        );
        // Three points on a line: the closing edge runs back over the others.
        assert!(crossing(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).is_some());
        // A vertex on a non-neighbouring edge.
        assert!(crossing(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 0.0], [0.0, 4.0]]).is_some());
        // A repeated point.
        assert!(crossing(&[[0.0, 0.0], [1.0, 0.0], [1.0, 0.0], [0.0, 1.0]]).is_some());
    }
}
