//! The union of many overlapping convex polygons (the stadiums a toolpath sweeps), merged in a
//! balanced tree.
//!
//! Source: divide and conquer for the union of polygons (F. P. Preparata, M. I. Shamos,
//! "Computational Geometry: An Introduction", Springer 1985, §1.2 and §7.2), each step a face
//! labelling of a planar arrangement (Z-level's `material::faces_where`). The polygons are split
//! into groups of consecutive ones, and neighbouring unions are merged pairwise, each merge
//! arranging only the boundaries of the two unions. A pass of a trochoidal or adaptive path
//! covers each point many times over, and a single arrangement of all its stadiums meets that
//! depth squared at every point; the tree meets each boundary once per level.
//!
//! A union is kept as its complement in a box a millimetre larger than it: the faces outside
//! every polygon are whole components (each edge of the arrangement has a polygon on one side),
//! where the faces inside are split by the polygons' edges. The union's boundary is the
//! complement's, less the box, and a point is in the union when it is in the box and not in the
//! complement (even-odd ray crossing on the complement's rings, banded by height).
//!
//! What a step may add to the union, within the arrangement's rounding: a boundary simplified
//! within `SIMPLIFY` moves at most that far either way, and where a complement face's
//! boundaries meet at a vertex its copies move `PINCH` into the face, a gap that keeps them
//! apart on the levels above. [`MARGIN`], by which the section shrinks every polygon first,
//! covers one such move and a simplification on each of the leaves, [`MAX_DEPTH`] merge levels,
//! the final subtraction and its straightening (`section`), so the union never covers more
//! than the polygons unshrunk.

use crate::zlevel::material::PINCH;
use crate::zlevel::material::PolyGrid;
use crate::zlevel::material::SIMPLIFY;
use crate::zlevel::material::SubtractError;
use crate::zlevel::material::faces_where;
use crate::zlevel::material::region_rings;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::Vec2;

/// Consecutive polygons united in one arrangement at the tree's leaves.
const LEAF: usize = 16;
/// The most merge levels; deeper trees are `too_large` (the vertex cap keeps them far lower).
pub(super) const MAX_DEPTH: usize = 18;
/// How far (mm) the section shrinks each swept polygon so the tree's union never covers more
/// than the polygons do (see the module note).
pub(super) const MARGIN: f64 = PINCH + SIMPLIFY * (MAX_DEPTH as f64 + 3.0);
/// How far (mm) a union's box lies outside the union.
const BOX_GAP: f64 = 1.0;
/// The most bands of the even-odd index, and the most edge copies per edge on average.
const MAX_BANDS: usize = 4096;
const COPIES_PER_EDGE: usize = 8;

/// Why the union failed.
#[derive(Debug)]
pub(super) enum UnionError {
    Subtract(SubtractError),
    /// More merge levels than [`MAX_DEPTH`].
    TooDeep,
}

impl From<SubtractError> for UnionError {
    fn from(e: SubtractError) -> Self {
        UnionError::Subtract(e)
    }
}

impl From<GeomError> for UnionError {
    fn from(e: GeomError) -> Self {
        UnionError::Subtract(SubtractError::Geom(e))
    }
}

/// A union of polygons: its box, the rings of its boundary (outer boundaries and holes) and
/// the even-odd index of its complement in the box.
pub(super) struct Union {
    bbox: Option<Aabb2>,
    rings: Vec<Vec<Vec2>>,
    complement: EvenOdd,
}

impl Union {
    fn empty() -> Self {
        Union {
            bbox: None,
            rings: Vec::new(),
            complement: EvenOdd::new(&[]),
        }
    }

    /// The rings of the union's boundary.
    pub(super) fn rings(&self) -> &[Vec<Vec2>] {
        &self.rings
    }

    /// Whether `p` lies in the union.
    pub(super) fn inside(&self, p: Vec2) -> bool {
        // Strictly inside the box: the union keeps `BOX_GAP` off it, and a point on the box's
        // right edge has no crossing to its right.
        self.bbox
            .is_some_and(|b| p.x > b.min.x && p.x < b.max.x && p.y > b.min.y && p.y < b.max.y)
            && !self.complement.inside(p)
    }

    /// The union in `bbox` bounded by the rings `kept`, which meet nothing else, and the
    /// boundary of the faces of the arrangement of `arranged` and the box's ring that
    /// `covered` accepts (see [`merge`]).
    fn build(
        bbox: Aabb2,
        mut arranged: Vec<Vec<Vec2>>,
        kept: Vec<Vec<Vec2>>,
        covered: &dyn Fn(Vec2) -> bool,
        limit: usize,
        cancel: &Cancel,
    ) -> Result<Union, UnionError> {
        let ring = box_ring(bbox);
        let mut all = if arranged.is_empty() {
            vec![ring.clone()]
        } else {
            arranged.push(ring.clone());
            let out = faces_where(
                &arranged,
                &|q| bbox.contains(q) && !covered(q),
                limit,
                cancel,
            )?;
            region_rings(&out, limit)?
        };
        all.extend(kept);
        let complement = EvenOdd::new(&all);
        // The box's ring comes back unchanged: nothing reaches within `BOX_GAP` of it.
        let rings = all.into_iter().filter(|r| !same_ring(r, &ring)).collect();
        Ok(Union {
            bbox: Some(bbox),
            rings,
            complement,
        })
    }
}

/// The union of the convex polygons `polys`, consecutive ones expected to lie near each other.
pub(super) fn union(
    polys: &[Vec<Vec2>],
    limit: usize,
    cancel: &Cancel,
) -> Result<Union, UnionError> {
    let mut level: Vec<Union> = Vec::new();
    for group in polys.chunks(LEAF) {
        let Some(bbox) = group
            .iter()
            .filter_map(|p| Aabb2::from_points(p.iter().copied()))
            .reduce(Aabb2::union)
        else {
            continue;
        };
        let grid = PolyGrid::new(group);
        level.push(Union::build(
            grow(bbox),
            group.to_vec(),
            Vec::new(),
            &|q| grid.covers(q),
            limit,
            cancel,
        )?);
    }
    let mut depth = 0usize;
    while level.len() > 1 {
        depth += 1;
        if depth > MAX_DEPTH {
            return Err(UnionError::TooDeep);
        }
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut it = level.into_iter();
        while let Some(a) = it.next() {
            match it.next() {
                Some(b) => next.push(merge(a, b, limit, cancel)?),
                None => next.push(a),
            }
        }
        level = next;
    }
    Ok(level.pop().unwrap_or_else(Union::empty))
}

/// The union of two unions. Only the rings whose boxes meet the other union's box are arranged:
/// a ring of A whose box misses B's meets no ring of B and neither encloses nor lies inside one,
/// so it bounds the union as it bounds A. With S the rings arranged and O the others, the
/// even-odd insides satisfy A ∪ B = (EO(S_A) ∪ EO(S_B)) ⊕ EO(O_A) ⊕ EO(O_B): inside a ring of
/// O_A, B and S_B hold nothing; outside every ring of O, A = EO(S_A) and B = EO(S_B). So the
/// arrangement of S labels its faces by EO(S_A) ∪ EO(S_B), and the rings of O join its result.
fn merge(a: Union, b: Union, limit: usize, cancel: &Cancel) -> Result<Union, UnionError> {
    let (Some(ba), Some(bb)) = (a.bbox, b.bbox) else {
        return Ok(if a.bbox.is_some() { a } else { b });
    };
    let split = |rings: Vec<Vec<Vec2>>, other: Aabb2| -> (Vec<Vec<Vec2>>, Vec<Vec<Vec2>>) {
        rings
            .into_iter()
            .partition(|r| Aabb2::from_points(r.iter().copied()).is_some_and(|rb| meets(rb, other)))
    };
    let (sa, oa) = split(a.rings, bb);
    let (sb, ob) = split(b.rings, ba);
    let (ia, ib) = (EvenOdd::new(&sa), EvenOdd::new(&sb));
    let mut arranged = sa;
    arranged.extend(sb);
    let mut kept = oa;
    kept.extend(ob);
    Union::build(
        ba.union(bb),
        arranged,
        kept,
        &|q| ia.inside(q) || ib.inside(q),
        limit,
        cancel,
    )
}

/// Whether the closed boxes meet.
fn meets(a: Aabb2, b: Aabb2) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

/// `b` grown by [`BOX_GAP`] on every side.
fn grow(b: Aabb2) -> Aabb2 {
    let g = Vec2::new(BOX_GAP, BOX_GAP);
    Aabb2 {
        min: b.min - g,
        max: b.max + g,
    }
}

/// The box's outline, counter-clockwise.
fn box_ring(b: Aabb2) -> Vec<Vec2> {
    vec![
        b.min,
        Vec2::new(b.max.x, b.min.y),
        b.max,
        Vec2::new(b.min.x, b.max.y),
    ]
}

/// Whether ring `r` has the same points as `box_ring` (in any rotation or direction).
fn same_ring(r: &[Vec2], box_ring: &[Vec2]) -> bool {
    r.len() == box_ring.len() && box_ring.iter().all(|p| r.contains(p))
}

/// Even-odd point containment in closed rings, the edges binned in horizontal bands.
pub(super) struct EvenOdd {
    min_y: f64,
    band: f64,
    bands: Vec<Vec<(Vec2, Vec2)>>,
}

impl EvenOdd {
    pub(super) fn new(rings: &[Vec<Vec2>]) -> Self {
        let edges: Vec<(Vec2, Vec2)> = rings
            .iter()
            .flat_map(|r| {
                let n = r.len();
                (0..n).filter_map(move |i| Some((*r.get(i)?, *r.get((i + 1) % n)?)))
            })
            .filter(|(a, b)| a.y != b.y)
            .collect();
        let lo = edges
            .iter()
            .map(|e| e.0.y.min(e.1.y))
            .fold(f64::INFINITY, f64::min);
        let hi = edges
            .iter()
            .map(|e| e.0.y.max(e.1.y))
            .fold(f64::NEG_INFINITY, f64::max);
        if edges.is_empty() || !(lo.is_finite() && hi.is_finite()) {
            return EvenOdd {
                min_y: 0.0,
                band: 1.0,
                bands: Vec::new(),
            };
        }
        let span = (hi - lo).max(1e-9);
        let mut n = ((edges.len() as f64).sqrt() as usize).clamp(1, MAX_BANDS);
        // Fewer bands while the edges would be copied into too many of them.
        loop {
            let band = span / n as f64;
            let copies: usize = edges
                .iter()
                .map(|e| {
                    let y0 = ((e.0.y.min(e.1.y) - lo) / band) as usize;
                    let y1 = ((e.0.y.max(e.1.y) - lo) / band) as usize;
                    y1.min(n - 1).saturating_sub(y0.min(n - 1)) + 1
                })
                .fold(0usize, usize::saturating_add);
            if n == 1 || copies <= edges.len().saturating_mul(COPIES_PER_EDGE) {
                break;
            }
            n = (n / 2).max(1);
        }
        let band = span / n as f64;
        let mut bands = vec![Vec::new(); n];
        for e in edges {
            let y0 = (((e.0.y.min(e.1.y) - lo) / band) as usize).min(n - 1);
            let y1 = (((e.0.y.max(e.1.y) - lo) / band) as usize).min(n - 1);
            for b in bands.iter_mut().take(y1 + 1).skip(y0) {
                b.push(e);
            }
        }
        EvenOdd {
            min_y: lo,
            band,
            bands,
        }
    }

    /// Whether `p` lies inside an odd number of the rings.
    pub(super) fn inside(&self, p: Vec2) -> bool {
        let k = (p.y - self.min_y) / self.band;
        if k.is_nan() || k < 0.0 {
            return false;
        }
        let Some(edges) = self.bands.get(k as usize) else {
            return false;
        };
        let mut inside = false;
        for &(a, b) in edges {
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::m;

    fn square(x: f64, y: f64, h: f64) -> Vec<Vec2> {
        vec![
            Vec2::new(x - h, y - h),
            Vec2::new(x + h, y - h),
            Vec2::new(x + h, y + h),
            Vec2::new(x - h, y + h),
        ]
    }

    /// Squares overlapping in a row, a second row far away and one square inside a ring of
    /// others (a hole with an island): more than a leaf each, so the tree merges unions that
    /// overlap, unions far apart and rings passed through. The union agrees with the squares at
    /// every sample point not within the margin of a square's edge.
    #[test]
    fn the_tree_unites_what_the_polygons_cover() {
        let mut polys = Vec::new();
        for k in 0..40 {
            polys.push(square(1.0 + 0.3 * k as f64, 1.0, 0.5));
        }
        for k in 0..40 {
            polys.push(square(1.0 + 0.3 * k as f64, 30.0, 0.4));
        }
        // A ring of squares around (40, 15) with a hole, and a square in the hole.
        for k in 0..36 {
            let a = k as f64 * m::PI / 18.0;
            polys.push(square(40.0 + 5.0 * m::cos(a), 15.0 + 5.0 * m::sin(a), 1.0));
        }
        polys.push(square(40.0, 15.0, 1.0));
        let u = union(&polys, 1 << 20, &Cancel::never()).unwrap();
        let inside = |p: Vec2, h: f64, s: &[Vec2]| {
            p.x > s[0].x + h && p.x < s[2].x - h && p.y > s[0].y + h && p.y < s[2].y - h
        };
        let (mut held, mut out) = (0, 0);
        for i in 0..500 {
            for j in 0..320 {
                let p = Vec2::new(0.1 * i as f64, 0.1 * j as f64 + 0.013);
                let covered = polys.iter().any(|s| inside(p, 1e-3, s));
                let near = polys.iter().any(|s| inside(p, -1e-3, s));
                if covered {
                    assert!(u.inside(p), "{p}");
                    held += 1;
                } else if !near {
                    assert!(!u.inside(p), "{p}");
                    out += 1;
                }
            }
        }
        assert!(held > 1000 && out > 100_000, "{held} {out}");
        // The boundary: the two rows' outlines, and the ring's outer and inner outlines and the
        // island.
        assert_eq!(u.rings().len(), 5);
    }

    #[test]
    fn nothing_unites_to_nothing() {
        let u = union(&[], 1 << 20, &Cancel::never()).unwrap();
        assert!(u.rings().is_empty() && !u.inside(Vec2::ZERO));
    }

    #[test]
    fn even_odd_counts_nested_rings() {
        let eo = EvenOdd::new(&[square(0.0, 0.0, 2.0), square(0.0, 0.0, 1.0)]);
        assert!(!eo.inside(Vec2::new(0.0, 0.0)));
        assert!(eo.inside(Vec2::new(1.5, 0.0)));
        assert!(!eo.inside(Vec2::new(3.0, 0.0)));
        assert!(!eo.inside(Vec2::new(f64::NAN, 0.0)));
        assert!(!EvenOdd::new(&[]).inside(Vec2::ZERO));
    }
}
