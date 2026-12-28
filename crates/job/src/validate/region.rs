//! Whether a declared region's polygon (D141) is simple: through `pathcraft_geom`'s crossing
//! search ([`loop_crossings`]), which visits segments through a spatial grid and stops at
//! [`pathcraft_geom::MAX_CROSSINGS`], so a polygon of any length is checked in bounded
//! time.

use pathcraft_geom::GeomError;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::loop_crossings;

/// Why the polygon `p` (closed implicitly, at least three finite points) is not simple, or
/// `None`. Edges that cross, touch or fold back on each other are not simple, and neither is a
/// point repeated next to itself (an edge of no length).
pub(super) fn problem(p: &[[f64; 2]]) -> Option<String> {
    let vertices = p
        .iter()
        .map(|q| Vertex::line(Vec2::new(q[0], q[1])))
        .collect();
    let polyline = match Polyline::new(vertices, true) {
        Ok(l) => l,
        Err(GeomError::ZeroLength { vertex }) => {
            return Some(format!(
                "the edge from point {vertex} has no length (a repeated point)"
            ));
        }
        Err(e) => return Some(format!("not a polygon: {e}")),
    };
    match loop_crossings(&[polyline], 1) {
        Ok(c) => c.list.first().map(|k| {
            format!(
                "the polygon crosses or touches itself at ({}, {})",
                k.at.x, k.at.y
            )
        }),
        Err(e) => Some(format!("not a polygon: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::problem;

    #[test]
    fn a_square_and_a_concave_cross_are_simple() {
        assert_eq!(
            problem(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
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
        assert_eq!(problem(&cross), None);
    }

    #[test]
    fn a_bow_tie_a_fold_a_touch_and_a_repeat_are_not() {
        let bow_tie = problem(&[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]).unwrap();
        assert!(bow_tie.contains("(0.5, 0.5)"), "{bow_tie}");
        // Three points on a line: the closing edge runs back over the others.
        assert!(problem(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).is_some());
        // A vertex on a non-neighbouring edge.
        assert!(problem(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 0.0], [0.0, 4.0]]).is_some());
        // A repeated point.
        let repeat = problem(&[[0.0, 0.0], [1.0, 0.0], [1.0, 0.0], [0.0, 1.0]]).unwrap();
        assert!(repeat.contains("point 1"), "{repeat}");
    }
}
