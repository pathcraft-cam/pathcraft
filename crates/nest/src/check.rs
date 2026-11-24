//! Placed parts checked with PathCraft's own `f64` geometry: every part on the sheet, clear of
//! the sheet's holes, and no two parts closer than the separation.
//!
//! Source: the distance between two polygons is the least distance between their edges, or 0
//! when one holds a point of the other (M. de Berg et al., "Computational Geometry: Algorithms
//! and Applications", 3rd ed., Springer 2008, §2.1 for segment intersection; point in polygon by
//! the crossing number, J. O'Rourke, "Computational Geometry in C", 2nd ed., §7.4).
//!
//! The check reads the parts' true outlines (not grown, arcs as arcs), placed by the placements
//! as stored in the job. Each outline's outer boundary is made a polygon that holds it, within
//! [`TOLERANCE`] (circumscribed where an arc bends away from the part, chords where it bends
//! into it; holes filled), so a measured gap is never larger than the true one: a layout that
//! passes keeps at least the separation, up to [`SLACK`]. The extent on the sheet is the exact
//! bounding box of the placed boundary, arcs' extremes included. A part in another part's hole
//! counts as an overlap here (its filled outline overlaps); the strategies' `check_holes` names
//! it as such.
//!
//! The work is bounded: pairs are found by a sweep over the parts' boxes grown by the
//! separation and measured as they are found, and only edges within reach of the other part are
//! compared. At most `max_findings` findings are kept, the rest only counted; once that many are
//! found and one of them is decisive (the caller's judgement, e.g. one that refuses the layout),
//! the sweep stops. A [fixed](Placed::fixed) part (one that lies where it is, not placed by
//! nesting) is measured only against the parts that are not fixed.

use crate::NestError;
use crate::Placement;
use crate::Rect;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

/// How far (mm) the check's polygons may lie outside an outline's arcs.
pub const TOLERANCE: f64 = 1e-4;
/// How much (mm) a gap may fall short of the separation, or a part reach beyond the sheet, and
/// still pass: room for the rounding of a turn.
pub const SLACK: f64 = 1e-6;
/// The most points of all the polygons together.
pub const MAX_POINTS: usize = 4_000_000;
/// Pairs compared between two checks of the cancellation token.
const PER_CHECK: usize = 256;

/// A part at its placement: its outline (regions in the job frame, before the placement).
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub regions: &'a [Region],
    pub placement: Placement,
    /// The part lies where it is (not placed by nesting): it is measured against the parts that
    /// are not fixed, never against another fixed part, the sheet or its holes.
    pub fixed: bool,
}

/// What a finding is about besides its part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    /// Another part, by index.
    Part(usize),
    /// A hole of the sheet, by index.
    Hole(usize),
}

/// A place where the layout breaks a rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// Part `part` reaches beyond the sheet: its extent.
    OffSheet { part: usize, extent: Aabb2 },
    /// Part `part` overlaps `other` near `at`.
    Overlap { part: usize, other: Other, at: Vec2 },
    /// Part `part` comes `gap` mm from `other` near `at`, closer than the separation.
    TooClose {
        part: usize,
        other: Other,
        gap: f64,
        at: Vec2,
    },
}

/// The result of [`check`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    /// Every finding, by part in order, then by what it is about.
    pub findings: Vec<Finding>,
    /// The smallest gap measured between two parts or a part and a hole (only pairs whose boxes
    /// come within twice the separation plus 1 mm of each other are measured); `None` when none
    /// did.
    pub min_gap: Option<f64>,
    /// Findings beyond the first `max_findings`, counted, not kept.
    pub more: usize,
    /// The sweep stopped early (`max_findings` found, one of them decisive): there may be
    /// findings beyond `findings` and `more`, and `min_gap` covers only what was measured.
    pub stopped: bool,
    /// A decisive finding was found. The first one is always among `findings` (it takes the
    /// place of the last finding that is not decisive when the cap is reached).
    pub decisive: bool,
}

/// Findings as they are found: the first `cap` kept, the rest counted, but never the first
/// decisive one.
struct Found<'d> {
    kept: Vec<Finding>,
    more: usize,
    cap: usize,
    decisive: &'d dyn Fn(&Finding) -> bool,
    seen_decisive: bool,
}

impl Found<'_> {
    fn push(&mut self, f: Finding) {
        let first_decisive = !self.seen_decisive && (self.decisive)(&f);
        if first_decisive {
            self.seen_decisive = true;
        }
        if self.kept.len() < self.cap {
            self.kept.push(f);
            return;
        }
        self.more = self.more.saturating_add(1);
        // The first decisive finding is kept in place of the last one that is not: what
        // decides the outcome is never only counted.
        if first_decisive
            && let Some(slot) = self.kept.iter_mut().rev().find(|k| !(self.decisive)(k))
        {
            *slot = f;
        }
    }

    /// The cap reached and a decisive finding among them: nothing more is needed.
    fn done(&self) -> bool {
        self.seen_decisive && self.kept.len() >= self.cap
    }
}

/// A part's polygons, placed.
struct Poly {
    rings: Vec<Vec<Vec2>>,
    bbox: Aabb2,
}

/// Checks the layout of `parts` on `sheet` with `holes` (rectangles of the job frame where no
/// part may come) at `separation` (mm, finite, 0 or more), keeping at most `max_findings`
/// findings (module docs); `decisive` says which finding settles the outcome, so that the check
/// may stop once `max_findings` are found and one of them is decisive. A part's outline that
/// cannot be placed or made a polygon is an error naming it; `cancel` stops the check.
pub fn check(
    parts: &[Placed<'_>],
    sheet: Rect,
    holes: &[Rect],
    separation: f64,
    max_findings: usize,
    decisive: &dyn Fn(&Finding) -> bool,
    cancel: &Cancel,
) -> Result<Report, NestError> {
    if !(separation.is_finite() && separation >= 0.0) {
        return Err(NestError::Invalid {
            item: None,
            message: format!(
                "the separation must be a finite number of 0 mm or more, not {separation}"
            ),
        });
    }
    if !sheet.is_valid() {
        return Err(NestError::Invalid {
            item: None,
            message: "the sheet must be a finite rectangle with an area".into(),
        });
    }
    let mut report = Report::default();
    let mut found = Found {
        kept: Vec::new(),
        more: 0,
        cap: max_findings,
        decisive,
        seen_decisive: false,
    };
    let mut budget = MAX_POINTS;
    let mut polys = Vec::with_capacity(parts.len());
    for (k, p) in parts.iter().enumerate() {
        if k.is_multiple_of(PER_CHECK) {
            cancel.check().map_err(|_| NestError::Cancelled)?;
        }
        let poly = placed(p, k, &mut budget)?;
        let inside = poly.bbox.min.x >= sheet.min.x - SLACK
            && poly.bbox.min.y >= sheet.min.y - SLACK
            && poly.bbox.max.x <= sheet.max.x + SLACK
            && poly.bbox.max.y <= sheet.max.y + SLACK;
        if !inside && !p.fixed {
            found.push(Finding::OffSheet {
                part: k,
                extent: poly.bbox,
            });
        }
        polys.push(poly);
    }
    let mut hole_polys = Vec::with_capacity(holes.len());
    for (h, r) in holes.iter().enumerate() {
        if !r.is_valid() {
            return Err(NestError::Invalid {
                item: None,
                message: format!("hole {h} is not a finite rectangle with an area"),
            });
        }
        hole_polys.push(Poly {
            rings: vec![vec![
                r.min,
                Vec2::new(r.max.x, r.min.y),
                r.max,
                Vec2::new(r.min.x, r.max.y),
            ]],
            bbox: Aabb2 {
                min: r.min,
                max: r.max,
            },
        });
    }

    // Pairs whose boxes come within the reach: a sweep over the boxes' left edges, each pair
    // measured as it is found. The reach is beyond the separation, so that the smallest gap of a
    // packed layout is measured.
    let fixed = |k: usize| parts.get(k).is_some_and(|p| p.fixed);
    let reach = 2.0 * separation + 1.0;
    let mut order: Vec<usize> = (0..polys.len()).collect();
    order.sort_by(|&a, &b| {
        let ka = polys.get(a).map_or(0.0, |p| p.bbox.min.x);
        let kb = polys.get(b).map_or(0.0, |p| p.bbox.min.x);
        ka.total_cmp(&kb).then(a.cmp(&b))
    });
    let mut compared = 0usize;
    'sweep: for (n, &i) in order.iter().enumerate() {
        let Some(a) = polys.get(i) else { continue };
        for &j in order.iter().skip(n + 1) {
            let Some(b) = polys.get(j) else { continue };
            if b.bbox.min.x > a.bbox.max.x + reach {
                break;
            }
            compared = compared.saturating_add(1);
            if compared.is_multiple_of(PER_CHECK) {
                cancel.check().map_err(|_| NestError::Cancelled)?;
            }
            if (fixed(i) && fixed(j)) || !near(a.bbox, b.bbox, reach) {
                continue;
            }
            let (lo, hi) = (i.min(j), i.max(j));
            let (Some(pa), Some(pb)) = (polys.get(lo), polys.get(hi)) else {
                continue;
            };
            let m = measure(pa, pb, reach);
            note(&mut report, &mut found, lo, Other::Part(hi), m, separation);
            if found.done() {
                report.stopped = true;
                break 'sweep;
            }
        }
    }
    if !report.stopped {
        'holes: for (i, a) in polys.iter().enumerate() {
            if i.is_multiple_of(PER_CHECK) {
                cancel.check().map_err(|_| NestError::Cancelled)?;
            }
            if fixed(i) {
                continue;
            }
            for (h, b) in hole_polys.iter().enumerate() {
                if near(a.bbox, b.bbox, reach) {
                    let m = measure(a, b, reach);
                    note(&mut report, &mut found, i, Other::Hole(h), m, separation);
                    if found.done() {
                        report.stopped = true;
                        break 'holes;
                    }
                }
            }
        }
    }
    let mut findings = found.kept;
    findings.sort_by_key(|f| match f {
        Finding::OffSheet { part, .. } => (*part, 0, (0, 0)),
        Finding::Overlap { part, other, .. } | Finding::TooClose { part, other, .. } => {
            (*part, 1, other_key(*other))
        }
    });
    report.findings = findings;
    report.more = found.more;
    report.decisive = found.seen_decisive;
    Ok(report)
}

fn other_key(o: Other) -> (u8, usize) {
    match o {
        Other::Part(k) => (0, k),
        Other::Hole(k) => (1, k),
    }
}

/// What [`measure`] found between two polygons.
enum Measure {
    /// Farther apart than the reach.
    Far,
    Overlap(Vec2),
    Gap(f64, Vec2),
}

fn note(
    report: &mut Report,
    found: &mut Found<'_>,
    part: usize,
    other: Other,
    m: Measure,
    separation: f64,
) {
    match m {
        Measure::Far => {}
        Measure::Overlap(at) => {
            report.min_gap = Some(0.0);
            found.push(Finding::Overlap { part, other, at });
        }
        Measure::Gap(gap, at) => {
            report.min_gap = Some(report.min_gap.map_or(gap, |g| g.min(gap)));
            if gap < separation - SLACK {
                found.push(Finding::TooClose {
                    part,
                    other,
                    gap,
                    at,
                });
            }
        }
    }
}

fn near(a: Aabb2, b: Aabb2, reach: f64) -> bool {
    a.min.x <= b.max.x + reach
        && b.min.x <= a.max.x + reach
        && a.min.y <= b.max.y + reach
        && b.min.y <= a.max.y + reach
}

/// Part `k` placed: its outer boundaries as polygons that hold them, and their exact box.
fn placed(p: &Placed<'_>, k: usize, budget: &mut usize) -> Result<Poly, NestError> {
    let pl = p.placement;
    if !(pl.angle_deg.is_finite() && pl.offset.is_finite()) {
        return Err(NestError::Invalid {
            item: Some(k),
            message: format!(
                "the placement (turned by {}°, moved by {}) is not finite",
                pl.angle_deg, pl.offset
            ),
        });
    }
    let mut rings = Vec::with_capacity(p.regions.len());
    let mut bbox: Option<Aabb2> = None;
    for r in p.regions {
        let outer = Polyline::new(
            r.outer()
                .vertices()
                .iter()
                .map(|v| Vertex::arc(pl.apply(v.p), v.bulge))
                .collect(),
            true,
        )
        .map_err(|e| NestError::Invalid {
            item: Some(k),
            message: format!("the outline at its placement is not valid: {e}"),
        })?;
        let b = outer.bbox();
        bbox = Some(bbox.map_or(b, |x| x.union(b)));
        // Counter-clockwise (a rigid motion keeps the turning sense): the part lies left.
        let ring = outer
            .linearize_avoiding(TOLERANCE, *budget, Some(Side::Left))
            .map_err(|_| NestError::TooLarge {
                item: Some(k),
                message: format!(
                    "the outlines need more than {MAX_POINTS} points to be checked at \
                     {TOLERANCE} mm"
                ),
            })?;
        *budget = budget.saturating_sub(ring.len());
        rings.push(ring);
    }
    let Some(bbox) = bbox else {
        return Err(NestError::Invalid {
            item: Some(k),
            message: "the outline has no region".into(),
        });
    };
    Ok(Poly { rings, bbox })
}

/// The gap between `a` and `b` (overlap when one holds a point of the other or their edges
/// cross), or `Far` when it exceeds `reach`.
fn measure(a: &Poly, b: &Poly, reach: f64) -> Measure {
    // A vertex of one inside the other: one holds the other, or they overlap.
    for (x, y) in [(a, b), (b, a)] {
        for ring in &x.rings {
            for &p in ring {
                if y.bbox_contains(p) && y.rings.iter().any(|r| inside(r, p)) {
                    return Measure::Overlap(p);
                }
            }
        }
    }
    let ea = edges_near(a, b.bbox, reach);
    let eb = edges_near(b, a.bbox, reach);
    let mut best: Option<(f64, Vec2)> = None;
    for &(p, q) in &ea {
        let eab = Aabb2 {
            min: p.min(q),
            max: p.max(q),
        };
        for &(r, s) in &eb {
            let ebb = Aabb2 {
                min: r.min(s),
                max: r.max(s),
            };
            let limit = best.map_or(reach, |(d, _)| d.min(reach));
            if !near(eab, ebb, limit) {
                continue;
            }
            if crosses(p, q, r, s) {
                return Measure::Overlap(cross_point(p, q, r, s));
            }
            let (d, at) = seg_seg(p, q, r, s);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, at));
            }
        }
    }
    match best {
        Some((d, at)) if d <= reach => Measure::Gap(d, at),
        _ => Measure::Far,
    }
}

impl Poly {
    fn bbox_contains(&self, p: Vec2) -> bool {
        p.x >= self.bbox.min.x
            && p.x <= self.bbox.max.x
            && p.y >= self.bbox.min.y
            && p.y <= self.bbox.max.y
    }
}

/// The edges of `x` whose box comes within `reach` of `bb`.
fn edges_near(x: &Poly, bb: Aabb2, reach: f64) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for ring in &x.rings {
        let n = ring.len();
        for i in 0..n {
            let (Some(&p), Some(&q)) = (ring.get(i), ring.get((i + 1) % n)) else {
                continue;
            };
            let eb = Aabb2 {
                min: p.min(q),
                max: p.max(q),
            };
            if near(eb, bb, reach) {
                out.push((p, q));
            }
        }
    }
    out
}

/// Crossing-number test: `p` strictly inside the closed polygon `ring` (a point on its boundary
/// may land on either side; the edge distance then is 0).
fn inside(ring: &[Vec2], p: Vec2) -> bool {
    let n = ring.len();
    let mut odd = false;
    for i in 0..n {
        let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
            continue;
        };
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                odd = !odd;
            }
        }
    }
    odd
}

/// Whether segments pq and rs cross properly (each strictly separates the other's ends).
fn crosses(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
    let d1 = (q - p).cross(r - p);
    let d2 = (q - p).cross(s - p);
    let d3 = (s - r).cross(p - r);
    let d4 = (s - r).cross(q - r);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn cross_point(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> Vec2 {
    let d = q - p;
    let e = s - r;
    let den = d.cross(e);
    if den == 0.0 {
        return (p + q) * 0.5;
    }
    let t = (r - p).cross(e) / den;
    p + d * t
}

/// The least distance between segments pq and rs (not crossing), and the midpoint of the
/// closest points.
fn seg_seg(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> (f64, Vec2) {
    let mut best = (f64::INFINITY, p);
    for (x, a, b) in [(p, r, s), (q, r, s), (r, p, q), (s, p, q)] {
        let c = closest(x, a, b);
        let d = (x - c).length();
        if d < best.0 {
            best = (d, (x + c) * 0.5);
        }
    }
    best
}

fn closest(x: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((x - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    a + d * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
        let outer = Polyline::new(
            vec![
                Vertex::line(Vec2::new(x0, y0)),
                Vertex::line(Vec2::new(x1, y0)),
                Vertex::line(Vec2::new(x1, y1)),
                Vertex::line(Vec2::new(x0, y1)),
            ],
            true,
        )
        .unwrap();
        Region::new(outer, vec![]).unwrap()
    }

    fn disc(c: Vec2, r: f64) -> Region {
        let outer = Polyline::new(
            vec![
                Vertex::arc(c + Vec2::new(r, 0.0), 1.0),
                Vertex::arc(c - Vec2::new(r, 0.0), 1.0),
            ],
            true,
        )
        .unwrap();
        Region::new(outer, vec![]).unwrap()
    }

    fn at(x: f64, y: f64, deg: f64) -> Placement {
        Placement {
            angle_deg: deg,
            offset: Vec2::new(x, y),
        }
    }

    fn sheet() -> Rect {
        Rect {
            min: Vec2::new(0.0, 0.0),
            max: Vec2::new(100.0, 50.0),
        }
    }

    fn run(parts: &[(&[Region], Placement)], holes: &[Rect], sep: f64) -> Report {
        let placed: Vec<Placed> = parts
            .iter()
            .map(|(r, p)| Placed {
                regions: r,
                placement: *p,
                fixed: false,
            })
            .collect();
        check(
            &placed,
            sheet(),
            holes,
            sep,
            usize::MAX,
            &|_| false,
            &Cancel::never(),
        )
        .unwrap()
    }

    #[test]
    fn the_gap_between_two_parts_is_measured_exactly() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        // The second at x = 26 to 46: 6 mm apart.
        let r = run(
            &[(&a, at(0.0, 0.0, 0.0)), (&a, at(26.0, 0.0, 0.0))],
            &[],
            6.0,
        );
        assert!(r.findings.is_empty(), "{r:?}");
        assert!((r.min_gap.unwrap() - 6.0).abs() < 1e-12);
        let r = run(
            &[(&a, at(0.0, 0.0, 0.0)), (&a, at(25.9, 0.0, 0.0))],
            &[],
            6.0,
        );
        assert!(
            matches!(r.findings.as_slice(), [Finding::TooClose { part: 0, other: Other::Part(1), gap, .. }] if (gap - 5.9).abs() < 1e-9),
            "{r:?}"
        );
    }

    /// A turned part: a 20 × 10 rectangle a quarter turn about the origin covers x from -10 to 0.
    #[test]
    fn placements_turn_then_move() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        let r = run(
            &[(&a, at(10.0, 0.0, 90.0)), (&a, at(16.0, 0.0, 0.0))],
            &[],
            6.0,
        );
        assert!(r.findings.is_empty(), "{r:?}");
        assert!((r.min_gap.unwrap() - 6.0).abs() < 1e-9);
    }

    #[test]
    fn overlaps_and_containment_are_found() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        let small = [rect(0.0, 0.0, 2.0, 2.0)];
        // A cross: no vertex inside the other, edges cross.
        let tall = [rect(0.0, 0.0, 4.0, 30.0)];
        let r = run(
            &[(&a, at(0.0, 20.0, 0.0)), (&tall, at(8.0, 10.0, 0.0))],
            &[],
            1.0,
        );
        assert!(
            matches!(
                r.findings.as_slice(),
                [Finding::Overlap {
                    part: 0,
                    other: Other::Part(1),
                    ..
                }]
            ),
            "{r:?}"
        );
        let r = run(
            &[(&a, at(0.0, 0.0, 0.0)), (&small, at(5.0, 5.0, 0.0))],
            &[],
            1.0,
        );
        assert!(
            matches!(r.findings.as_slice(), [Finding::Overlap { .. }]),
            "{r:?}"
        );
        assert_eq!(r.min_gap, Some(0.0));
    }

    /// Arcs are measured outside the circle: two discs of radius 5 whose centres are 16 apart
    /// keep 6 mm.
    #[test]
    fn arcs_are_measured_conservatively() {
        let d = [disc(Vec2::new(0.0, 0.0), 5.0)];
        let r = run(
            &[(&d, at(10.0, 10.0, 0.0)), (&d, at(26.0, 10.0, 0.0))],
            &[],
            6.0,
        );
        let g = r.min_gap.unwrap();
        assert!(g <= 6.0 && g > 6.0 - 3.0 * TOLERANCE, "{g}");
        // Short of the separation only by the polygon's tolerance: flagged, never passed
        // wrongly.
        let r = run(
            &[(&d, at(10.0, 10.0, 0.0)), (&d, at(25.999, 10.0, 0.0))],
            &[],
            6.0,
        );
        assert!(
            matches!(r.findings.as_slice(), [Finding::TooClose { .. }]),
            "{r:?}"
        );
    }

    #[test]
    fn parts_off_the_sheet_and_near_holes_are_found() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        let hole = Rect {
            min: Vec2::new(50.0, 0.0),
            max: Vec2::new(60.0, 10.0),
        };
        let r = run(
            &[
                (&a, at(85.0, 0.0, 0.0)),
                (&a, at(25.0, 0.0, 0.0)),
                (&a, at(52.0, 20.0, 0.0)),
                (&a, at(55.0, 5.0, 0.0)),
            ],
            &[hole],
            6.0,
        );
        assert!(
            matches!(r.findings[0], Finding::OffSheet { part: 0, .. }),
            "{r:?}"
        );
        assert!(
            r.findings.iter().any(|f| matches!(
                f,
                Finding::TooClose {
                    part: 1,
                    other: Other::Hole(0),
                    ..
                }
            )),
            "{r:?}"
        );
        assert!(
            r.findings.iter().any(|f| matches!(
                f,
                Finding::Overlap {
                    part: 3,
                    other: Other::Hole(0),
                    ..
                }
            )),
            "{r:?}"
        );
        // 10 mm above the hole: clear.
        assert!(
            !r.findings.iter().any(|f| matches!(
                f,
                Finding::TooClose {
                    part: 2,
                    other: Other::Hole(_),
                    ..
                } | Finding::Overlap { part: 2, .. }
            )),
            "{r:?}"
        );
    }

    #[test]
    fn hostile_values_are_errors() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        let p = [Placed {
            regions: &a,
            placement: at(f64::NAN, 0.0, 0.0),
            fixed: false,
        }];
        assert!(matches!(
            check(
                &p,
                sheet(),
                &[],
                1.0,
                usize::MAX,
                &|_| false,
                &Cancel::never()
            ),
            Err(NestError::Invalid { item: Some(0), .. })
        ));
        let ok = [Placed {
            regions: &a,
            placement: at(0.0, 0.0, 0.0),
            fixed: false,
        }];
        assert!(
            check(
                &ok,
                sheet(),
                &[],
                f64::INFINITY,
                usize::MAX,
                &|_| false,
                &Cancel::never()
            )
            .is_err()
        );
        assert!(
            check(
                &ok,
                sheet(),
                &[],
                -1.0,
                usize::MAX,
                &|_| false,
                &Cancel::never()
            )
            .is_err()
        );
        let bad = Rect {
            min: Vec2::new(1.0, 0.0),
            max: Vec2::new(0.0, 1.0),
        };
        assert!(check(&ok, bad, &[], 1.0, usize::MAX, &|_| false, &Cancel::never()).is_err());
        assert!(
            check(
                &ok,
                sheet(),
                &[bad],
                1.0,
                usize::MAX,
                &|_| false,
                &Cancel::never()
            )
            .is_err()
        );
        assert_eq!(
            check(
                &ok,
                sheet(),
                &[],
                1.0,
                usize::MAX,
                &|_| false,
                &Cancel::after(0)
            ),
            Err(NestError::Cancelled)
        );
    }

    /// Many coincident parts (each pair overlaps): the findings are capped, the sweep stops once
    /// the cap is reached with a decisive finding, and without one every finding is counted.
    #[test]
    fn findings_are_capped_and_the_sweep_stops_once_decided() {
        let a = [rect(0.0, 0.0, 10.0, 10.0)];
        let placed: Vec<Placed> = (0..300)
            .map(|_| Placed {
                regions: &a,
                placement: at(5.0, 5.0, 0.0),
                fixed: false,
            })
            .collect();
        let pairs = 300 * 299 / 2;
        let r = check(&placed, sheet(), &[], 1.0, 20, &|_| false, &Cancel::never()).unwrap();
        assert_eq!(r.findings.len(), 20);
        assert_eq!(r.more, pairs - 20);
        assert!(!r.stopped);
        let overlap = |f: &Finding| matches!(f, Finding::Overlap { .. });
        let r = check(&placed, sheet(), &[], 1.0, 20, &overlap, &Cancel::never()).unwrap();
        assert_eq!(r.findings.len(), 20);
        assert_eq!(r.more, 0);
        assert!(r.stopped);
        assert_eq!(r.min_gap, Some(0.0));
    }

    /// A fixed part is measured against the placed parts only: not against another fixed part,
    /// the sheet or a hole.
    #[test]
    fn fixed_parts_meet_only_placed_parts() {
        let a = [rect(0.0, 0.0, 20.0, 10.0)];
        let hole = Rect {
            min: Vec2::new(50.0, 0.0),
            max: Vec2::new(60.0, 10.0),
        };
        let p = |x: f64, fixed: bool| Placed {
            regions: &a,
            placement: at(x, 0.0, 0.0),
            fixed,
        };
        // Two fixed parts on each other, one on the hole and beyond the sheet, a placed one on
        // the first fixed part.
        let parts = [
            p(0.0, true),
            p(5.0, true),
            p(85.0, true),
            p(52.0, true),
            p(10.0, false),
        ];
        let r = check(
            &parts,
            sheet(),
            &[hole],
            1.0,
            20,
            &|_| false,
            &Cancel::never(),
        )
        .unwrap();
        let pairs: Vec<(usize, Other)> =
            r.findings
                .iter()
                .map(|f| match f {
                    Finding::Overlap { part, other, .. }
                    | Finding::TooClose { part, other, .. } => (*part, *other),
                    Finding::OffSheet { part, .. } => (*part, Other::Hole(usize::MAX)),
                })
                .collect();
        assert_eq!(pairs, [(0, Other::Part(4)), (1, Other::Part(4))], "{r:?}");
    }

    /// More findings than the cap that are not decisive, then a decisive one: it is kept (in
    /// place of a warning) and the report says a decisive finding was found.
    #[test]
    fn a_decisive_finding_after_the_cap_is_kept() {
        let a = [rect(0.0, 0.0, 2.0, 2.0)];
        // 30 parts in a row 1 mm apart (closer than 1.5), then two overlapping far right.
        let mut placed: Vec<Placed> = (0..30)
            .map(|k| Placed {
                regions: &a,
                placement: at(f64::from(k) * 3.0, 0.0, 0.0),
                fixed: false,
            })
            .collect();
        for x in [95.0, 96.0] {
            placed.push(Placed {
                regions: &a,
                placement: at(x, 40.0, 0.0),
                fixed: false,
            });
        }
        let overlap = |f: &Finding| matches!(f, Finding::Overlap { .. });
        let r = check(&placed, sheet(), &[], 1.5, 20, &overlap, &Cancel::never()).unwrap();
        assert!(r.decisive, "{r:?}");
        assert_eq!(r.findings.len(), 20);
        assert_eq!(r.findings.iter().filter(|f| overlap(f)).count(), 1, "{r:?}");
        assert_eq!(r.more, 29 + 1 - 20);
    }
}
