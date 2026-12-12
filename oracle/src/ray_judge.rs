//! Gouge, leftover and coverage of a rotary setup on the tri-dexel rays (M6.8, D68;
//! docs/oracle.md §2 step 4, "On the tri-dexel rays").
//!
//! Every ray of the three directions knows the material it held at the start, the material it
//! holds now and, from the part's crossings (`Bvh::column_material`, `Bvh::line_material`), the
//! part along it. On each ray:
//! - **gouge**: material removed where the part is (start ∖ now ∩ part); its depth is its
//!   largest distance to the part's surface;
//! - **leftover**: material left outside the part (now ∖ part); its excess is its largest
//!   distance to the part's surface less the allowance. This is D54's measure normal to the
//!   surface in three dimensions: the distance itself, which the heightmap takes as a height
//!   times cos θ;
//! - **coverage**, at the part's surface: each stretch of the start outside the part
//!   (start ∖ part) that meets the part where a ray crosses its surface is one sample, covered
//!   when nothing of it is left by more than `scallop_max + tol.leftover`; the share of covered
//!   samples, over the three directions. A ray only samples the faces it crosses, so a face is
//!   sampled by the rays across it (the top of a part by the Z rays alone, as the heightmap's
//!   columns sample it). A stretch that meets no part (waste stock) is judged for leftover but
//!   is no sample.
//!
//! A stretch belongs to the part face nearest to its end at the part (its middle when it does
//! not touch the part), from the face of each triangle (`Expectations::faces`; without it the
//! part is one face). The largest distance along a stretch is found by Piyavskii's method: the
//! distance to the surface is 1-Lipschitz along a line, so `(f(a) + f(b) + |b − a|)/2` bounds it
//! on `[a, b]`, refined until the bound is within the accuracy of the best value, at most
//! [`STEPS`] evaluations (AGENTS.md rule 3). A search that runs out reports the largest bound
//! still open, never a value below the true largest one, and its finding says it is a bound.
//!
//! Source: S. A. Piyavskii, "An algorithm for finding the absolute extremum of a function",
//! USSR Comput. Math. and Math. Phys. 12(4), 1972; the part's crossings and distances in
//! [`crate::solid`]; the thread region's judging on tri-dexel columns (`thread_region.rs`), whose
//! measure this follows.

use crate::input::StockShape;
use crate::solid::Bvh;
use crate::tilted::Ray;
use crate::tridexel::TriDexel;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use std::collections::{BTreeMap, BinaryHeap};

/// Most evaluations of one largest-distance search.
pub(crate) const STEPS: usize = 4000;

/// The part's faces for attribution: one tree per face, the face ids in order.
pub(crate) struct Faces {
    trees: Vec<(u32, Bvh)>,
}

impl Faces {
    /// The faces of `part` by `ids` (one per triangle, as the caller has checked); `None`
    /// without ids: the part is one face.
    pub fn new(part: &Mesh, ids: Option<&[u32]>) -> Option<Faces> {
        let ids = ids?;
        let mut by: BTreeMap<u32, Vec<[Vec3; 3]>> = BTreeMap::new();
        for (t, &id) in part.iter_triangles().zip(ids) {
            by.entry(id).or_default().push(t);
        }
        Some(Faces {
            trees: by
                .into_iter()
                .map(|(id, tris)| (id, Bvh::from_triangles(tris)))
                .collect(),
        })
    }

    /// The face nearest to `p` (the lowest id on a tie).
    pub fn nearest(&self, p: Vec3) -> Option<u32> {
        let mut best: Option<(f64, u32)> = None;
        for (id, tree) in &self.trees {
            let limit = best.map_or(f64::INFINITY, |b| b.0);
            let d = tree.distance_within(p, limit);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, *id));
            }
        }
        best.map(|b| b.1)
    }
}

/// What the rays found, per face (`u32::MAX` for a part without faces).
#[derive(Debug, Clone, Default)]
pub(crate) struct Judged {
    /// Per face: samples, covered samples, leftover samples, the worst leftover excess and its
    /// point, and the largest covered excess (the scallop).
    pub faces: BTreeMap<u32, FaceTally>,
    /// The deepest gouge and its point, and the gouged rays.
    pub gouge: Option<(f64, Vec3)>,
    pub gouged_rays: u64,
    /// The deepest gouge is an upper bound: its search ran out of evaluations.
    pub gouge_bound: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FaceTally {
    pub samples: u64,
    pub covered: u64,
    pub leftover: u64,
    pub worst: Option<(f64, Vec3)>,
    /// The worst leftover is an upper bound: its search ran out of evaluations.
    pub worst_bound: bool,
    pub scallop: f64,
}

/// The tolerances of the judging (mm).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub gouge: f64,
    /// `scallop_max + tol.leftover`: leftover above it is a miss.
    pub slack: f64,
    pub allowance: f64,
}

/// `a ∖ b` for sorted disjoint interval lists.
fn minus(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(lo, hi) in a {
        let mut cur = lo;
        for &(bl, bh) in b {
            if bh <= cur || bl >= hi {
                continue;
            }
            if bl > cur {
                out.push((cur, bl));
            }
            cur = cur.max(bh);
        }
        if cur < hi {
            out.push((cur, hi));
        }
    }
    out
}

/// `a ∩ b` for sorted disjoint interval lists.
fn and(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(al, ah) in a {
        for &(bl, bh) in b {
            let (l, h) = (al.max(bl), ah.min(bh));
            if l < h {
                out.push((l, h));
            }
        }
    }
    out
}

/// The largest value of the 1-Lipschitz `f` on `[a, b]`, where, and whether it is a bound: to
/// `acc`, in at most `steps` evaluations (module docs). The interval with the largest bound is
/// split first, so the bound still open when the evaluations run out is as small as they allow;
/// then the value is that bound, at the peak of its cone, and the flag is set: an upper bound,
/// never a value below the true largest one.
fn max_lipschitz(
    f: &dyn Fn(f64) -> f64,
    a: f64,
    b: f64,
    acc: f64,
    steps: usize,
) -> (f64, f64, bool) {
    let (fa, fb) = (f(a), f(b));
    let mut best = if fa >= fb { (fa, a) } else { (fb, b) };
    let mut heap = BinaryHeap::new();
    heap.push(Open::new(a, b, fa, fb));
    let mut evals = 2usize;
    while let Some(o) = heap.pop() {
        if o.bound <= best.0 + acc {
            break;
        }
        if evals >= steps {
            let peak = (0.5 * (o.l + o.h) + 0.5 * (o.fh - o.fl)).clamp(o.l, o.h);
            return (o.bound, peak, true);
        }
        let m = 0.5 * (o.l + o.h);
        let fm = f(m);
        evals += 1;
        if fm > best.0 {
            best = (fm, m);
        }
        heap.push(Open::new(o.l, m, o.fl, fm));
        heap.push(Open::new(m, o.h, fm, o.fh));
    }
    (best.0, best.1, false)
}

/// An interval of [`max_lipschitz`] still open, ordered by its bound.
struct Open {
    bound: f64,
    l: f64,
    h: f64,
    fl: f64,
    fh: f64,
}

impl Open {
    fn new(l: f64, h: f64, fl: f64, fh: f64) -> Self {
        let bound = (fl + fh + (h - l)) / 2.0;
        Self {
            bound,
            l,
            h,
            fl,
            fh,
        }
    }
}

impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.bound.total_cmp(&o.bound).is_eq()
    }
}

impl Eq for Open {}

impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Open {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.bound.total_cmp(&o.bound)
    }
}

/// The part along `ray` within `[lo, hi]`.
fn part_along(part: &Bvh, fam: usize, ray: &Ray, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    let o = ray.o;
    match fam {
        0 => part.column_material(o.x, o.y, lo, hi),
        1 => part.line_material(0, [o.x, o.y, o.z], lo, hi),
        _ => part.line_material(1, [o.x, o.y, o.z], lo, hi),
    }
}

/// Judges every ray of `tdx` (module docs).
pub(crate) fn judge(
    tdx: &TriDexel,
    shape: &StockShape,
    part: &Bvh,
    faces: Option<&Faces>,
    lim: Limits,
) -> Judged {
    let mut out = Judged::default();
    let face_of = |p: Vec3| faces.and_then(|f| f.nearest(p)).unwrap_or(u32::MAX);
    tdx.each_material(shape, |fam, ray, start, now| {
        let (s0, s1) = (f64::from(start[0]), f64::from(start[1]));
        let start = [(s0, s1)];
        let now: Vec<(f64, f64)> = now
            .iter()
            .map(|i| (f64::from(i[0]), f64::from(i[1])))
            .collect();
        let solid = part_along(part, fam, ray, s0, s1);
        let dist = |s: f64| part.distance(ray.at(s));
        // Gouges: removed where the part is.
        for (l, h) in and(&minus(&start, &now), &solid) {
            let (d, at, bound) = max_lipschitz(&dist, l, h, lim.gouge / 4.0, STEPS);
            if d > lim.gouge {
                out.gouged_rays += 1;
                if out.gouge.is_none_or(|g| d > g.0) {
                    out.gouge = Some((d, ray.at(at)));
                    out.gouge_bound = bound;
                }
            }
        }
        // Samples: the start outside the part, each judged by what is left of it.
        let left = minus(&now, &solid);
        for (l, h) in minus(&start, &solid) {
            let touches = |v: f64| solid.iter().any(|&(a, b)| a == v || b == v);
            let anchor = if touches(l) {
                l
            } else if touches(h) {
                h
            } else {
                0.5 * (l + h)
            };
            let face = face_of(ray.at(anchor));
            let mut worst: Option<(f64, f64, bool)> = None;
            for (a, b) in and(&left, &[(l, h)]) {
                let (d, at, bound) = max_lipschitz(&dist, a, b, lim.slack / 4.0, STEPS);
                let excess = d - lim.allowance;
                if worst.is_none_or(|w| excess > w.0) {
                    worst = Some((excess, at, bound));
                }
            }
            let sample = touches(l) || touches(h);
            let tally = out.faces.entry(face).or_default();
            if sample {
                tally.samples += 1;
            }
            match worst {
                Some((e, at, bound)) if e > lim.slack => {
                    tally.leftover += 1;
                    if tally.worst.is_none_or(|w| e > w.0) {
                        tally.worst = Some((e, ray.at(at)));
                        tally.worst_bound = bound;
                    }
                }
                Some((e, _, _)) if sample => {
                    tally.covered += 1;
                    tally.scallop = tally.scallop.max(e);
                }
                _ if sample => tally.covered += 1,
                _ => {}
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_algebra() {
        let a = [(0.0, 10.0)];
        assert_eq!(
            minus(&a, &[(2.0, 3.0), (5.0, 12.0)]),
            vec![(0.0, 2.0), (3.0, 5.0)]
        );
        assert_eq!(
            and(&a, &[(2.0, 3.0), (9.0, 12.0)]),
            vec![(2.0, 3.0), (9.0, 10.0)]
        );
        assert_eq!(minus(&a, &[]), vec![(0.0, 10.0)]);
    }

    #[test]
    fn the_largest_distance_is_found_to_the_accuracy() {
        // A tent: 1-Lipschitz, its top 3 at s = 4 on [0, 10].
        let f = |s: f64| 3.0 - (s - 4.0).abs();
        let (v, at, bound) = max_lipschitz(&f, 0.0, 10.0, 1e-4, STEPS);
        assert!(
            (v - 3.0).abs() < 1e-4 && (at - 4.0).abs() < 1e-3 && !bound,
            "{v} {at} {bound}"
        );
    }

    #[test]
    fn a_search_out_of_evaluations_reports_an_upper_bound() {
        // A saw of slope 1, 10 000 teeth 1e-3 wide with tops off the bisection points: to 1e-9
        // the search needs far more than the cap, so the value must be a bound at or above
        // the true top, and flagged.
        let f = |s: f64| 5e-4 - (s.rem_euclid(1e-3) - 5e-4).abs();
        let truth = 5e-4;
        for steps in [3, 10, 50, STEPS] {
            let (v, _, bound) = max_lipschitz(&f, 0.0, 10.0, 1e-9, steps);
            assert!(
                v >= truth,
                "steps {steps}: {v} below the true largest value {truth}"
            );
            assert!(
                bound,
                "steps {steps}: the cap was hit but the value is not flagged"
            );
        }
        // With an accuracy the cap allows, the same search certifies its value.
        let (v, _, bound) = max_lipschitz(&f, 0.0, 10.0, 1e-2, STEPS);
        assert!(!bound && (v - truth).abs() <= 1e-2, "{v} {bound}");
    }
}
