//! Unreachable material: what a round tool cannot reach, located and measured.
//!
//! Source: mathematical morphology (J. Serra, "Image Analysis and Mathematical Morphology",
//! Academic Press 1982, ch. II, opening and closing). A round tool of radius r moving inside a
//! region T reaches exactly its opening, (T ⊖ r) ⊕ r, computed here with two offsets; working
//! outside T it leaves the closing, (T ⊕ r) ⊖ r. The difference between the larger and the
//! smaller set is the material left behind (or left over) in corners and necks. Its pieces lie
//! where the two boundaries part; each is found from boundary samples and measured by sampling
//! a grid around it.
//!
//! Regions that work from outside are closed together: the dilation of a union is the union of
//! the dilations (Serra, ch. II), which one offset of all boundaries gives, so the closing holds
//! the gaps between regions the tool cannot pass and the holes it cannot enter. Those pieces need
//! not touch the closing's boundary, so they are taken from the exact difference of the two sets
//! (`geom::difference`) instead of from boundary samples.
//!
//! The grid is decided row by row: each boundary's crossings of a row's line are computed once
//! and sorted, and a sample lies inside a boundary when an odd number of them lie right of it.
//! That is the crossing-number test of [`Region::contains`] (Haines, "Point in Polygon
//! Strategies", Graphics Gems IV, 1994) on the same crossings, so every sample is decided as that
//! test decides it.

use crate::Diagnostic;
use crate::Severity;
use crate::code;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;

/// Pieces smaller than this (mm²) are not reported (roadmap M1 exit criterion).
pub const MIN_AREA: f64 = 0.1;
/// Boundary points farther than this (mm) from the other set's boundary mark a piece.
const APART: f64 = 1e-3;
/// Grid cell size (mm) when measuring a piece, and the most samples per side.
const CELL: f64 = 0.05;
const MAX_GRID: usize = 512;
/// At most this many pieces are reported one by one; the rest are counted.
const MAX_REPORTED: usize = 20;
/// Boundary points searched between two checks of the cancellation token.
const CHECK_POINTS: usize = 16;

/// The opening of `target` by a disc of radius `r`: what a tool of radius r inside it reaches.
pub fn opening(target: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for t in target {
        for z in t.offset(-r, OffsetLimits::default())? {
            out.extend(z.offset(r, OffsetLimits::default())?);
        }
    }
    Ok(out)
}

/// The regions `set` grown by `r` (mm) together: the union of their offsets, merged where they
/// meet. Every boundary of the set is offset in one go, so what lies within `r` of two regions
/// belongs to one result.
pub fn grow(set: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    pathcraft_geom::offset_regions(set, r, OffsetLimits::default())
}

/// The closing of `target` by a disc of radius `r`: what stays when a tool of radius r works
/// around it from outside. The regions are grown together ([`grow`]): a gap between two of
/// them that the tool cannot pass is part of the closing, as is a hole it cannot enter.
pub fn closing(target: &[Region], r: f64) -> Result<Vec<Region>, GeomError> {
    let mut out = Vec::new();
    for g in grow(target, r)? {
        out.extend(g.offset(-r, OffsetLimits::default())?);
    }
    Ok(out)
}

/// Why [`exact_pieces`] has no result.
#[derive(Debug, Clone, PartialEq)]
pub enum ExactError {
    Cancelled,
    Geom(GeomError),
}

impl From<GeomError> for ExactError {
    fn from(e: GeomError) -> Self {
        ExactError::Geom(e)
    }
}

impl From<Cancelled> for ExactError {
    fn from(_: Cancelled) -> Self {
        ExactError::Cancelled
    }
}

/// The pieces of `larger` minus `smaller`, exactly: for each connected piece a point in or
/// beside it (its centre of area, on its linearised outer boundary less its holes, rounded to
/// 0.001 mm) and its area, in the order of the difference. Unlike [`pieces`] it finds the
/// pieces that do not touch `larger`'s boundary (a hole filled by a closing) and measures a
/// long piece whole (the strip between two parts). `cancel` is checked before the difference
/// and for every piece.
pub fn exact_pieces(
    larger: &[Region],
    smaller: &[Region],
    cancel: &Cancel,
) -> Result<Vec<(Vec2, f64)>, ExactError> {
    cancel.check()?;
    let diff = pathcraft_geom::difference(larger, smaller, OffsetLimits::default())?;
    let mut out = Vec::with_capacity(diff.len());
    for piece in &diff {
        cancel.check()?;
        // Centre of area by the shoelace sums (holes run clockwise and subtract themselves).
        let (mut a2, mut c) = (0.0, Vec2::ZERO);
        for b in std::iter::once(piece.outer()).chain(piece.holes()) {
            let pts = b.linearize(1e-3, 200_000)?;
            let n = pts.len();
            for i in 0..n {
                let (Some(&p), Some(&q)) = (pts.get(i), pts.get((i + 1) % n)) else {
                    continue;
                };
                let w = p.cross(q);
                a2 += w;
                c = c + (p + q) * w;
            }
        }
        let at = if a2.abs() > f64::MIN_POSITIVE {
            c * (1.0 / (3.0 * a2))
        } else {
            piece.bbox().min
        };
        let round = |x: f64| (x * 1000.0).round() / 1000.0;
        out.push((Vec2::new(round(at.x), round(at.y)), piece.area()));
    }
    Ok(out)
}

/// Boundary points of `set`: vertices and segment midpoints of a fine linearisation.
fn boundary_points(set: &[Region]) -> Vec<Vec<Vec2>> {
    set.iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .filter_map(|b| {
            let pts = b.linearize(1e-3, 200_000).ok()?;
            let n = pts.len();
            let mut out = Vec::with_capacity(2 * n);
            for i in 0..n {
                let (Some(&a), Some(&c)) = (pts.get(i), pts.get((i + 1) % n)) else {
                    continue;
                };
                out.push(a);
                out.push((a + c) * 0.5);
            }
            Some(out)
        })
        .collect()
}

/// Whether `p` lies within `APART` of the boundary through the points `rings` (each a closed
/// ring of vertices and midpoints, in order).
fn near_any(rings: &[Vec<Vec2>], p: Vec2) -> bool {
    rings.iter().any(|ring| {
        let n = ring.len();
        (0..n).any(|i| {
            let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                return false;
            };
            let d = b - a;
            let dd = d.dot(d);
            let t = if dd > 0.0 {
                ((p - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (a + d * t)).length() <= APART
        })
    })
}

/// The pieces of `larger` minus `smaller` (with `smaller` ⊆ `larger`): for each, a point inside
/// it and its area. `reach` widens the measuring box around a piece's boundary samples. The
/// search takes seconds on a large level of Z-level roughing, so it checks `cancel` as it goes
/// (M2e.9).
pub fn pieces(
    larger: &[Region],
    smaller: &[Region],
    reach: f64,
    cancel: &Cancel,
) -> Result<Vec<(Vec2, f64)>, Cancelled> {
    let large_b = boundary_points(larger);
    let small_b = boundary_points(smaller);
    // Runs of consecutive boundary points of `larger` that are off `smaller`'s boundary.
    let mut clusters: Vec<Vec<Vec2>> = Vec::new();
    for ring in &large_b {
        let mut off: Vec<bool> = Vec::with_capacity(ring.len());
        for chunk in ring.chunks(CHECK_POINTS) {
            cancel.check()?;
            off.extend(chunk.iter().map(|p| !near_any(&small_b, *p)));
        }
        if !off.iter().any(|&o| o) {
            continue;
        }
        // Start after an "on" point so a run that wraps the start is not split.
        let n = ring.len();
        let start = off.iter().position(|&o| !o).unwrap_or(0);
        let mut run: Vec<Vec2> = Vec::new();
        for k in 1..=n {
            let i = (start + k) % n;
            match (off.get(i), ring.get(i)) {
                (Some(true), Some(&p)) => run.push(p),
                _ => {
                    if !run.is_empty() {
                        clusters.push(std::mem::take(&mut run));
                    }
                }
            }
        }
        if !run.is_empty() {
            clusters.push(run);
        }
    }
    let mut out = Vec::new();
    for c in clusters {
        let Some(mut bb) = Aabb2::from_points(c.iter().copied()) else {
            continue;
        };
        bb.min = bb.min - Vec2::new(reach, reach);
        bb.max = bb.max + Vec2::new(reach, reach);
        let size = bb.size();
        let (nx, ny) = (
            ((size.x / CELL).ceil() as usize).clamp(16, MAX_GRID),
            ((size.y / CELL).ceil() as usize).clamp(16, MAX_GRID),
        );
        let grid = Grid {
            min: bb.min,
            cell: Vec2::new(size.x / nx as f64, size.y / ny as f64),
            nx,
            ny,
        };
        let mask = grid.mask(larger, smaller, cancel)?;
        // Summed column by column: the centre's last bits depend on the order.
        let mut hits = 0usize;
        let mut sum = Vec2::ZERO;
        for i in 0..nx {
            for j in 0..ny {
                if mask.get(j * nx + i) == Some(&true) {
                    hits += 1;
                    sum = sum + grid.sample(i, j);
                }
            }
        }
        if hits > 0 {
            let area = hits as f64 * grid.cell.x * grid.cell.y;
            out.push((sum * (1.0 / hits as f64), area));
        }
    }
    Ok(out)
}

/// The sample grid around one piece: `nx` × `ny` cells of size `cell` from `min`, sampled at
/// their centres.
struct Grid {
    min: Vec2,
    cell: Vec2,
    nx: usize,
    ny: usize,
}

impl Grid {
    /// The centre of cell (i, j). Its y depends on `j` alone, so a row shares one line.
    fn sample(&self, i: usize, j: usize) -> Vec2 {
        self.min
            + Vec2::new(
                self.cell.x * (i as f64 + 0.5),
                self.cell.y * (j as f64 + 0.5),
            )
    }

    /// Whether each sample lies in `larger` and not in `smaller`, row by row (index j·nx + i),
    /// checking `cancel` before each row.
    fn mask(
        &self,
        larger: &[Region],
        smaller: &[Region],
        cancel: &Cancel,
    ) -> Result<Vec<bool>, Cancelled> {
        let mut mask = Vec::with_capacity(self.nx.saturating_mul(self.ny));
        for j in 0..self.ny {
            cancel.check()?;
            let y = self.sample(0, j).y;
            let large = RowCrossings::new(larger, y);
            let small = RowCrossings::new(smaller, y);
            mask.extend((0..self.nx).map(|i| {
                let x = self.sample(i, j).x;
                large.contains(x) && !small.contains(x)
            }));
        }
        Ok(mask)
    }
}

/// A set of regions along the line at one height: for each region whose outer boundary crosses
/// the line, that boundary's crossings and those of each hole that crosses it, each sorted. A
/// boundary without crossings contains no point of the line.
struct RowCrossings(Vec<(Vec<f64>, Vec<Vec<f64>>)>);

impl RowCrossings {
    fn new(set: &[Region], y: f64) -> Self {
        let sorted = |b: &Polyline| {
            let mut xs = Vec::new();
            b.row_crossings(y, &mut xs);
            xs.sort_by(f64::total_cmp);
            xs
        };
        RowCrossings(
            set.iter()
                .filter_map(|r| {
                    let outer = sorted(r.outer());
                    (!outer.is_empty()).then(|| {
                        let holes = r.holes().iter().map(sorted);
                        (outer, holes.filter(|h| !h.is_empty()).collect())
                    })
                })
                .collect(),
        )
    }

    /// Whether the set contains the point at `x` on the line, as [`Region::contains`] decides.
    fn contains(&self, x: f64) -> bool {
        self.0.iter().any(|(outer, holes)| {
            odd_right_of(outer, x) && !holes.iter().any(|h| odd_right_of(h, x))
        })
    }
}

/// Whether an odd number of the sorted crossings `xs` are greater than `x`. `xs` holds no NaN,
/// so the crossings not greater than `x` form a prefix (all of them when `x` is NaN, as the
/// point test counts none then).
fn odd_right_of(xs: &[f64], x: f64) -> bool {
    let not_right = xs.partition_point(|c| c.partial_cmp(&x) != Some(std::cmp::Ordering::Greater));
    xs.len().saturating_sub(not_right) % 2 == 1
}

/// Warnings for the pieces larger than [`MIN_AREA`]: what the tool leaves in corners and necks,
/// each at its point at height `z` of the workpiece frame (the level it is left on).
pub fn report(pieces: &[(Vec2, f64)], z: f64, pointer: &str, what: &str) -> Vec<Diagnostic> {
    let big: Vec<&(Vec2, f64)> = pieces.iter().filter(|p| p.1 > MIN_AREA).collect();
    let mut out: Vec<Diagnostic> = big
        .iter()
        .take(MAX_REPORTED)
        .map(|(p, a)| Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: pointer.to_owned(),
            message: format!("about {a:.2} mm² {what} near {}", crate::place(*p)),
            at: Some(Vec3::new(p.x, p.y, z)),
        })
        .collect();
    if big.len() > MAX_REPORTED {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: pointer.to_owned(),
            message: format!("{} more such places", big.len() - MAX_REPORTED),
            at: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vertex;
    use pathcraft_geom::m;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn region(pts: &[(f64, f64)]) -> Region {
        Region::new(
            Polyline::new(
                pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
                true,
            )
            .unwrap(),
            vec![],
        )
        .unwrap()
    }

    /// The per-sample test the rows stand for: every sample against every boundary segment.
    fn mask_per_sample(grid: &Grid, larger: &[Region], smaller: &[Region]) -> Vec<bool> {
        let contains = |set: &[Region], p: Vec2| set.iter().any(|r| r.contains(p));
        let mut out = Vec::new();
        for j in 0..grid.ny {
            for i in 0..grid.nx {
                let p = grid.sample(i, j);
                out.push(contains(larger, p) && !contains(smaller, p));
            }
        }
        out
    }

    /// SplitMix64 (Steele, Lea, Flood, "Fast splittable pseudorandom number generators",
    /// OOPSLA 2014): a fixed seed gives the same cases on every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }

        /// A coordinate on the half-millimetre lattice in [0, 8].
        fn lattice(&mut self) -> f64 {
            self.below(17) as f64 * 0.5
        }
    }

    fn closed(vs: Vec<Vertex>) -> Option<Polyline> {
        Polyline::new(vs, true).ok()
    }

    /// A circle through two lattice points: its top and bottom lie on the lattice too.
    fn circle(c: Vec2, r: f64) -> Option<Polyline> {
        closed(vec![
            Vertex::arc(c - v(r, 0.0), 1.0),
            Vertex::arc(c + v(r, 0.0), 1.0),
        ])
    }

    /// A boundary of lattice vertices (many on sample rows and columns, some edges horizontal),
    /// a circle, or a star of off-lattice vertices; its segments are lines and arcs of assorted
    /// bulges, half circles among them (tangent to a lattice row at their extremes).
    fn random_boundary(rng: &mut Rng) -> Option<Polyline> {
        const BULGES: [f64; 8] = [
            1.0,
            -1.0,
            0.5,
            -0.5,
            0.25,
            -0.25,
            0.414_213_562_373_095_1,
            -2.0,
        ];
        let bulge = |rng: &mut Rng| match rng.below(3) {
            0 => BULGES[rng.below(BULGES.len())],
            1 => rng.unit() * 1.6 - 0.8,
            _ => 0.0,
        };
        match rng.below(5) {
            0 => {
                let c = v(rng.lattice(), rng.lattice());
                circle(c, 0.5 * (1 + rng.below(6)) as f64)
            }
            1 => {
                let c = v(rng.lattice(), rng.lattice());
                let n = 3 + rng.below(8);
                let vs = (0..n)
                    .map(|k| {
                        let t = 2.0 * m::PI * k as f64 / n as f64;
                        let r = 0.5 + 3.0 * rng.unit();
                        Vertex::arc(c + v(m::cos(t), m::sin(t)) * r, bulge(rng))
                    })
                    .collect();
                closed(vs)
            }
            _ => {
                let n = 3 + rng.below(7);
                let vs = (0..n)
                    .map(|_| Vertex::arc(v(rng.lattice(), rng.lattice()), bulge(rng)))
                    .collect();
                closed(vs)
            }
        }
    }

    fn random_set(rng: &mut Rng) -> Vec<Region> {
        let mut set = Vec::new();
        for _ in 0..1 + rng.below(3) {
            let Some(outer) = random_boundary(rng) else {
                continue;
            };
            let holes = (0..rng.below(3))
                .filter_map(|_| random_boundary(rng))
                .collect();
            if let Ok(r) = Region::new(outer, holes) {
                set.push(r);
            }
        }
        set
    }

    /// Samples on the half-millimetre lattice (exactly on vertices, horizontal edges and the
    /// extremes of half circles), or on a grid of arbitrary origin and pitch.
    fn random_grid(rng: &mut Rng) -> Grid {
        if rng.below(2) == 0 {
            Grid {
                min: v(-1.25, -1.25),
                cell: v(0.5, 0.5),
                nx: 21,
                ny: 21,
            }
        } else {
            Grid {
                min: v(-1.0 + rng.unit(), -1.0 + rng.unit()),
                cell: v(0.05 + 0.4 * rng.unit(), 0.05 + 0.4 * rng.unit()),
                nx: 16 + rng.below(40),
                ny: 16 + rng.below(40),
            }
        }
    }

    /// How many samples lie exactly on a crossing of a boundary of `set`: the tie cases.
    fn on_crossing(grid: &Grid, set: &[Region]) -> usize {
        let mut n = 0;
        for j in 0..grid.ny {
            let y = grid.sample(0, j).y;
            let mut xs = Vec::new();
            for r in set {
                for b in std::iter::once(r.outer()).chain(r.holes()) {
                    b.row_crossings(y, &mut xs);
                }
            }
            n += (0..grid.nx)
                .filter(|&i| xs.contains(&grid.sample(i, j).x))
                .count();
        }
        n
    }

    #[test]
    fn rows_decide_every_sample_as_the_point_test() {
        let mut rng = Rng(0x5eed_2e10);
        let (mut samples, mut inside, mut ties) = (0usize, 0usize, 0usize);
        for case in 0..600 {
            let larger = random_set(&mut rng);
            let smaller = random_set(&mut rng);
            let grid = random_grid(&mut rng);
            let rows = grid.mask(&larger, &smaller, &Cancel::never()).unwrap();
            assert_eq!(
                rows,
                mask_per_sample(&grid, &larger, &smaller),
                "case {case}: {larger:?} minus {smaller:?}"
            );
            // The sets alone, too, so the holes and outer boundaries are each compared.
            assert_eq!(
                grid.mask(&larger, &[], &Cancel::never()).unwrap(),
                mask_per_sample(&grid, &larger, &[])
            );
            samples += rows.len();
            inside += rows.iter().filter(|&&b| b).count();
            ties += on_crossing(&grid, &larger) + on_crossing(&grid, &smaller);
        }
        // The cases are not trivial: many samples inside, many exactly on a crossing.
        assert!(inside > samples / 20, "{inside} of {samples}");
        assert!(ties > 1000, "{ties} samples on a crossing");
    }

    #[test]
    fn rows_agree_on_offset_results() {
        // Opening and closing outputs: arcs of arbitrary centre and radius, as `pieces` meets them.
        let mut rng = Rng(0x000f_f5e7);
        let (mut compared, mut inside) = (0, 0);
        for case in 0..40 {
            // A simple star-shaped part, with a round hole half the time.
            let c = v(rng.lattice(), rng.lattice());
            let n = 3 + rng.below(8);
            let vs = (0..n)
                .map(|k| {
                    let t = 2.0 * m::PI * (k as f64 + 0.3 * rng.unit()) / n as f64;
                    let r = 1.5 + 2.5 * rng.unit();
                    Vertex::arc(c + v(m::cos(t), m::sin(t)) * r, 0.6 * rng.unit() - 0.3)
                })
                .collect();
            let holes = if rng.below(2) == 0 {
                circle(c, 0.5).into_iter().collect()
            } else {
                vec![]
            };
            let target: Vec<Region> = closed(vs)
                .and_then(|outer| Region::new(outer, holes).ok())
                .into_iter()
                .collect();
            let r = 0.25 + 1.0 * rng.unit();
            let (Ok(open), Ok(close)) = (opening(&target, r), closing(&target, r)) else {
                continue;
            };
            for (larger, smaller) in [(&target, &open), (&close, &target)] {
                let grid = Grid {
                    min: c - v(6.0, 6.0) + v(rng.unit(), rng.unit()) * 0.1,
                    cell: v(0.05, 0.05) + v(rng.unit(), rng.unit()) * 0.01,
                    nx: 240,
                    ny: 240,
                };
                let rows = grid.mask(larger, smaller, &Cancel::never()).unwrap();
                assert_eq!(rows, mask_per_sample(&grid, larger, smaller), "case {case}");
                compared += 1;
                inside += rows.iter().filter(|&&b| b).count();
            }
        }
        assert!(
            compared > 40 && inside > 1000,
            "{compared} sets, {inside} samples inside"
        );
    }

    #[test]
    fn odd_right_of_counts_crossings_greater_than_x() {
        let xs = [-1.0, 0.0, 0.0, 2.5];
        assert!(!odd_right_of(&xs, -2.0)); // 4 right of it
        assert!(odd_right_of(&xs, -1.0)); // 3: a crossing at x itself does not count
        assert!(odd_right_of(&xs, 0.0) && odd_right_of(&xs, -0.0));
        assert!(odd_right_of(&xs, 1.0) && !odd_right_of(&xs, 2.5));
        assert!(!odd_right_of(&xs, f64::NAN)); // the point test counts none for NaN
        assert!(!odd_right_of(&[], 0.0));
    }

    #[test]
    fn square_corners_are_found_and_measured() {
        let sq = [region(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (0.0, 20.0),
        ])];
        let r = 3.0;
        let open = opening(&sq, r).unwrap();
        let p = pieces(&sq, &open, r, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 4, "{p:?}");
        // Each corner leaves r²(1 − π/4); the 0.05 mm sampling grid measures it within 5 %.
        let corner = r * r * (1.0 - m::PI / 4.0);
        for (c, a) in &p {
            assert!((a - corner).abs() < 0.05 * corner, "{a} vs {corner}");
            let to_corner = [v(0.0, 0.0), v(40.0, 0.0), v(40.0, 20.0), v(0.0, 20.0)]
                .iter()
                .map(|k| (*k - *c).length())
                .fold(f64::INFINITY, f64::min);
            assert!(to_corner < r, "{c}");
        }
        let d = report(&p, -2.0, "/x", "left uncut");
        assert_eq!(d.len(), 4);
        assert!(d[0].message.contains("left uncut near"));
        // Each warning carries its piece's point at the level it is left on.
        for (d, (c, _)) in d.iter().zip(&p) {
            assert_eq!(d.at, Some(Vec3::new(c.x, c.y, -2.0)));
        }
        // A small tool's corners are below the reporting threshold: r = 0.5 leaves 0.054 mm².
        let p = pieces(&sq, &opening(&sq, 0.5).unwrap(), 0.5, &Cancel::never()).unwrap();
        assert!(report(&p, 0.0, "/x", "left uncut").is_empty());
    }

    #[test]
    fn inside_corners_stay_when_cutting_around() {
        // An L-shaped part: its one inside corner keeps material when cut from outside.
        let l = [region(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (10.0, 10.0),
            (10.0, 30.0),
            (0.0, 30.0),
        ])];
        let r = 3.0;
        let close = closing(&l, r).unwrap();
        let p = pieces(&close, &l, r, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert!((p[0].0 - v(10.0, 10.0)).length() < r);
        let corner = r * r * (1.0 - m::PI / 4.0);
        assert!(
            (p[0].1 - corner).abs() < 0.05 * corner,
            "{} vs {corner}",
            p[0].1
        );
        // A convex part has none.
        let sq = [region(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ])];
        assert!(
            pieces(&closing(&sq, r).unwrap(), &sq, r, &Cancel::never())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn regions_are_closed_together() {
        // Two 10 x 20 parts 4 mm apart and a tool of radius 3: the closing holds the strip
        // between them, less what the tool rounds off at its two ends.
        let two = [
            region(&[(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)]),
            region(&[(14.0, 0.0), (24.0, 0.0), (24.0, 20.0), (14.0, 20.0)]),
        ];
        let close = closing(&two, 3.0).unwrap();
        assert_eq!(close.len(), 1);
        let p = exact_pieces(&close, &two, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(p[0].0, v(12.0, 10.0));
        assert!(p[0].1 > 70.0 && p[0].1 < 80.0, "{}", p[0].1);
        // Boundary samples find only its two ends, each measured in its own box.
        let sampled = pieces(&close, &two, 3.0, &Cancel::never()).unwrap();
        assert_eq!(sampled.len(), 2, "{sampled:?}");
        // 7 mm apart the tool passes: each part is its own closing and nothing is left.
        let apart = [
            region(&[(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)]),
            region(&[(17.0, 0.0), (27.0, 0.0), (27.0, 20.0), (17.0, 20.0)]),
        ];
        let close = closing(&apart, 3.0).unwrap();
        assert_eq!(close.len(), 2);
        assert!(
            exact_pieces(&close, &apart, &Cancel::never())
                .unwrap()
                .iter()
                .all(|p| p.1 < MIN_AREA)
        );
    }

    #[test]
    fn a_filled_hole_is_a_piece_though_it_touches_no_outer_boundary() {
        let outer = region(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let hole = Polyline::new(
            vec![
                Vertex::arc(v(22.0, 10.0), 1.0),
                Vertex::arc(v(18.0, 10.0), 1.0),
            ],
            true,
        )
        .unwrap();
        let part = [Region::new(outer.outer().clone(), vec![hole]).unwrap()];
        let close = closing(&part, 3.0).unwrap();
        assert!(close.iter().all(|r| r.holes().is_empty()));
        let p = exact_pieces(&close, &part, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(p[0].0, v(20.0, 10.0));
        assert!((p[0].1 - 4.0 * m::PI).abs() < 1e-6, "{}", p[0].1);
        // The boundary samples of the closing all lie on the part's outline: nothing found.
        assert!(
            pieces(&close, &part, 3.0, &Cancel::never())
                .unwrap()
                .is_empty()
        );
        // The corner of an L, found both ways, measures the same.
        let l = [region(&[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 10.0),
            (10.0, 10.0),
            (10.0, 30.0),
            (0.0, 30.0),
        ])];
        let close = closing(&l, 3.0).unwrap();
        let p = exact_pieces(&close, &l, &Cancel::never()).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        let corner = 9.0 * (1.0 - m::PI / 4.0);
        assert!((p[0].1 - corner).abs() < 1e-6, "{} vs {corner}", p[0].1);
        assert!((p[0].0 - v(10.0, 10.0)).length() < 3.0);
    }
}
