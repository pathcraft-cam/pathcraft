//! The material's boundary laid out for many engagement measurements: every segment with its
//! circle and box, every boundary cut into pieces monotone in y, both sorted into bands of y.
//!
//! Source: point containment is the crossing-number test (Haines, "Point in Polygon
//! Strategies", Graphics Gems IV, 1994) with its half-open rule, on arcs cut at their top and
//! bottom points, as `pathcraft_geom::Polyline::contains` applies it: the pieces, the rule
//! and the arithmetic of a crossing are the ones there, so a point is contained here exactly
//! when `Region::contains` says so. Sorting the boundary into bands of one coordinate is the
//! slab bucketing of the same text ("Bins" there); it only leaves out pieces that cannot count.
//!
//! **What is left out.** A piece from u to w crosses the row at height y only for
//! min(u.y, w.y) ≤ y < max(u.y, w.y) (the half-open rule), so a row reads the pieces of its
//! own band, and of those the ones whose largest x, plus [`PAD`], is right of the point. A
//! segment meets the tool's circle only within its box grown by [`PAD`], which is above every
//! tolerance `meet` is generous with ([`super::TOUCH`]). Neither changes a result; the gain is
//! that a measurement no longer visits the whole boundary, and that an arc's circle and sweep
//! (an arctangent) are computed once per material instead of once per sample.

use pathcraft_geom::ArcGeom;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;

/// How far (mm) a segment's box and a piece's largest x are grown before something is left
/// out: above `meet`'s tolerances and the rounding of a crossing's x.
const PAD: f64 = 1e-6;
/// Most bands of y.
const MAX_BANDS: usize = 512;
/// Boundary pieces per band, on average, that the number of bands aims at.
const PER_BAND: usize = 2;

/// A boundary segment with what `meet` needs of it.
pub(super) struct Edge {
    pub seg: Segment,
    pub arc: Option<ArcGeom>,
    min: Vec2,
    max: Vec2,
}

/// A piece of a boundary that is monotone in y: a line, or an arc between two of its ends and
/// its circle's top and bottom points.
struct Mono {
    u: Vec2,
    w: Vec2,
    /// Centre and radius of an arc's circle, and whether the piece lies on its right half.
    arc: Option<(Vec2, f64, bool)>,
    /// The boundary the piece belongs to.
    curve: usize,
    /// No point of the piece has a larger x.
    x_max: f64,
}

impl Mono {
    /// The x where the row at height `y` crosses the piece, if the half-open rule counts it:
    /// `curve::crossing` with the `x_at` of a line and of an arc's piece.
    fn crossing(&self, y: f64) -> Option<f64> {
        if (self.u.y > y) == (self.w.y > y) {
            return None;
        }
        Some(match self.arc {
            None => self.u.x + (y - self.u.y) / (self.w.y - self.u.y) * (self.w.x - self.u.x),
            Some((centre, radius, right)) => {
                let dy = y - centre.y;
                let dx = (radius * radius - dy * dy).max(0.0).sqrt();
                if right { centre.x + dx } else { centre.x - dx }
            }
        })
    }
}

/// One boundary: the outer one of a region with the range of its holes' curves, or a hole.
struct Curve {
    holes: Option<(usize, usize)>,
}

/// Items sorted into bands: `items[starts[b]..starts[b + 1]]` are those of band `b`.
#[derive(Default)]
struct Bands {
    starts: Vec<usize>,
    items: Vec<usize>,
}

impl Bands {
    /// `spans[i]` is the first and last band of item `i`.
    fn new(spans: &[(usize, usize)], bands: usize) -> Bands {
        let mut starts = vec![0usize; bands + 1];
        for &(b0, b1) in spans {
            for b in b0..=b1 {
                if let Some(n) = starts.get_mut(b + 1) {
                    *n += 1;
                }
            }
        }
        let mut total = 0usize;
        for n in &mut starts {
            total += *n;
            *n = total;
        }
        let mut next = starts.clone();
        let mut items = vec![0usize; total];
        for (i, &(b0, b1)) in spans.iter().enumerate() {
            for b in b0..=b1 {
                let slot = next.get_mut(b).and_then(|at| {
                    let k = *at;
                    *at += 1;
                    items.get_mut(k)
                });
                if let Some(slot) = slot {
                    *slot = i;
                }
            }
        }
        Bands { starts, items }
    }

    fn of(&self, band: usize) -> &[usize] {
        let range = self
            .starts
            .get(band)
            .zip(self.starts.get(band + 1))
            .map(|(&a, &b)| a..b);
        range.and_then(|r| self.items.get(r)).unwrap_or_default()
    }
}

/// Buffers a measurement reuses.
#[derive(Default)]
pub(super) struct Scratch {
    /// Per boundary: whether an odd number of its pieces are crossed right of the point.
    odd: Vec<bool>,
    touched: Vec<usize>,
    pub points: Vec<Vec2>,
}

/// Material prepared for engagement measurements ([`super::along_on`],
/// [`super::engagement_on`]): they read what they would on the regions it was made from.
pub struct Prepared {
    edges: Vec<Edge>,
    pieces: Vec<Mono>,
    curves: Vec<Curve>,
    /// The lowest y of the boundary and the bands per mm above it.
    y0: f64,
    per_mm: f64,
    bands: usize,
    edge_bands: Bands,
    piece_bands: Bands,
}

/// The length along an arc of `sweep` from the angle `start` at which it passes `angle`, when
/// it does so strictly inside: `curve::Segment::arc_or_line_crossings` finds an arc's top and
/// bottom points so.
fn passes(start: f64, sweep: f64, angle: f64) -> Option<f64> {
    let along = if sweep > 0.0 {
        angle - start
    } else {
        start - angle
    };
    let along = along.rem_euclid(2.0 * m::PI);
    (along > 0.0 && along < sweep.abs()).then_some(along)
}

impl Prepared {
    pub fn new(material: &[Region]) -> Prepared {
        let mut edges = Vec::new();
        let mut pieces = Vec::new();
        let mut curves = Vec::new();
        for region in material {
            let first = curves.len();
            let count = 1 + region.holes().len();
            for (k, boundary) in std::iter::once(region.outer())
                .chain(region.holes())
                .enumerate()
            {
                let curve = curves.len();
                curves.push(Curve {
                    holes: (k == 0).then_some((first + 1, first + count)),
                });
                if !boundary.is_closed() {
                    // An open curve contains nothing (`Polyline::contains`); its segments
                    // still split the circle.
                    edges.extend(boundary.segments().map(edge));
                    continue;
                }
                for s in boundary.segments() {
                    let e = edge(s);
                    monotone(&e, curve, &mut pieces);
                    edges.push(e);
                }
            }
        }
        let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
        for e in &edges {
            y0 = y0.min(e.min.y);
            y1 = y1.max(e.max.y);
        }
        let bands = (edges.len() / PER_BAND).clamp(1, MAX_BANDS);
        let per_mm = if y1 > y0 {
            bands as f64 / (y1 - y0)
        } else {
            0.0
        };
        let mut prepared = Prepared {
            edges,
            pieces,
            curves,
            y0,
            per_mm,
            bands,
            edge_bands: Bands::default(),
            piece_bands: Bands::default(),
        };
        let spans: Vec<_> = prepared
            .edges
            .iter()
            .map(|e| (prepared.band(e.min.y - PAD), prepared.band(e.max.y + PAD)))
            .collect();
        prepared.edge_bands = Bands::new(&spans, bands);
        let spans: Vec<_> = prepared
            .pieces
            .iter()
            .map(|p| {
                let (a, b) = (prepared.band(p.u.y), prepared.band(p.w.y));
                (a.min(b), a.max(b))
            })
            .collect();
        prepared.piece_bands = Bands::new(&spans, bands);
        prepared
    }

    /// The band of height `y`: rising with y, the first band for everything below the
    /// boundary (and for NaN), the last for everything above.
    fn band(&self, y: f64) -> usize {
        let b = ((y - self.y0) * self.per_mm).max(0.0);
        // A float to integer cast saturates and takes NaN to 0.
        (b as usize).min(self.bands - 1)
    }

    /// Whether `p` lies in the material: in a region's outer boundary and in none of its
    /// holes, as `Region::contains` decides it.
    pub(super) fn contains(&self, p: Vec2, scratch: &mut Scratch) -> bool {
        scratch.odd.resize(self.curves.len(), false);
        for &i in self.piece_bands.of(self.band(p.y)) {
            let Some(piece) = self.pieces.get(i) else {
                continue;
            };
            if piece.x_max + PAD < p.x {
                continue;
            }
            if piece.crossing(p.y).is_some_and(|x| x > p.x)
                && let Some(odd) = scratch.odd.get_mut(piece.curve)
            {
                *odd = !*odd;
                scratch.touched.push(piece.curve);
            }
        }
        let odd = |k: usize| scratch.odd.get(k).copied().unwrap_or(false);
        let inside = scratch.touched.iter().any(|&k| {
            let holes = self.curves.get(k).and_then(|c| c.holes);
            odd(k) && holes.is_some_and(|(from, to)| !(from..to).any(odd))
        });
        for k in scratch.touched.drain(..) {
            if let Some(odd) = scratch.odd.get_mut(k) {
                *odd = false;
            }
        }
        inside
    }

    /// Calls `f` once with every boundary segment that may meet the circle of radius `r`
    /// around `c`.
    pub(super) fn near(&self, c: Vec2, r: f64, mut f: impl FnMut(&Edge)) {
        let (first, last) = (self.band(c.y - r), self.band(c.y + r));
        for band in first..=last {
            for &i in self.edge_bands.of(band) {
                let Some(e) = self.edges.get(i) else {
                    continue;
                };
                // A segment in several bands is taken in the first of them that is asked.
                if self.band(e.min.y - PAD).max(first) != band {
                    continue;
                }
                if e.min.x - PAD > c.x + r
                    || e.max.x + PAD < c.x - r
                    || e.min.y - PAD > c.y + r
                    || e.max.y + PAD < c.y - r
                {
                    continue;
                }
                f(e);
            }
        }
    }
}

/// `s` with its circle and its box.
fn edge(s: Segment) -> Edge {
    let arc = s.arc();
    let (mut min, mut max) = (s.a.min(s.b), s.a.max(s.b));
    if let Some(g) = arc {
        let r0 = s.a - g.center;
        let start = m::atan2(r0.y, r0.x);
        let quarter = m::PI / 2.0;
        for (k, dir) in [
            (0.0, (1.0, 0.0)),
            (1.0, (0.0, 1.0)),
            (2.0, (-1.0, 0.0)),
            (3.0, (0.0, -1.0)),
        ] {
            if passes(start, g.sweep, k * quarter).is_some() {
                let q = g.center + Vec2::new(dir.0, dir.1) * g.radius;
                min = min.min(q);
                max = max.max(q);
            }
        }
    }
    Edge {
        seg: s,
        arc,
        min,
        max,
    }
}

/// Appends the pieces of `e`, a segment of the closed boundary `curve`, that are monotone in
/// y: the pieces `curve::Segment::arc_or_line_crossings` walks.
fn monotone(e: &Edge, curve: usize, out: &mut Vec<Mono>) {
    let s = &e.seg;
    let Some(g) = e.arc else {
        out.push(Mono {
            u: s.a,
            w: s.b,
            arc: None,
            curve,
            x_max: e.max.x,
        });
        return;
    };
    let r0 = s.a - g.center;
    let start = m::atan2(r0.y, r0.x);
    let mut breaks: Vec<(f64, Vec2)> = [(m::PI / 2.0, 1.0), (-m::PI / 2.0, -1.0)]
        .into_iter()
        .filter_map(|(angle, dy)| {
            passes(start, g.sweep, angle)
                .map(|along| (along, g.center + Vec2::new(0.0, dy * g.radius)))
        })
        .collect();
    breaks.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut u = s.a;
    for w in breaks.iter().map(|b| b.1).chain([s.b]) {
        // Counter-clockwise, y rises on the right half of the circle and falls on the left.
        let right = (w.y > u.y) == (g.sweep > 0.0);
        out.push(Mono {
            u,
            w,
            arc: Some((g.center, g.radius, right)),
            curve,
            x_max: if right {
                g.center.x + g.radius
            } else {
                u.x.max(w.x)
            },
        });
        u = w;
    }
}
