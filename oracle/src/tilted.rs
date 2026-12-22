//! The tri-dexel sweep at any fixed tool axis, and the rays' start in cylinder stock (M6.7;
//! docs/oracle.md §2 step 3, `TriDexel`).
//!
//! The cutter reaches from its tip along its axis `u` without end, its section at height `h`
//! above the tip a disc of radius `section(h)`, concave and nondecreasing in `h`
//! ([`crate::tridexel::section_radius`]). Such a cutter `C` is convex, so the solid a straight
//! move `p(t) = a + t·(b − a)` sweeps meets every line in one interval. For a ray
//! `q(s) = o + s·d` the set `{(t, s) : q(s) ∈ C + p(t)}` is the preimage of `C` under the affine
//! map `(t, s) ↦ q(s) − p(t)`, hence convex, and `F(t, s) = radial − section(h)` is jointly
//! convex there (`h = (q − p)·u` is affine, `radial` its distance from the axis is convex,
//! `section` concave and nondecreasing of an affine function). So:
//! - at a fixed `t`, the ray meets the cutter where `F(t, ·) ≤ 0`, an interval: the minimum by
//!   golden section, the ends by bisection;
//! - `m(t) = min_s F(t, s)` is convex, so the stretch of the move whose cutter meets the ray is
//!   an interval, found the same way;
//! - over that stretch the entry `s_lo(t)` is convex and the exit `s_hi(t)` concave, so the
//!   swept interval is their extremes, by golden section.
//!
//! Every search runs on a finite domain: the side `h ≥ 0` of the tip, intersected with the
//! ray's extent through the lattice, which also bounds the cutter's unbounded side along `u`.
//! Each search stops at `sweep_search_mm` of travel and after at most [`STEPS`] steps, never by
//! convergence alone (AGENTS.md rule 3). A bisection returns its outer end, so a chord is never
//! short by the bracket.
//!
//! Source: convexity of affine preimages and of the infimum of a jointly convex function over
//! a convex set, S. Boyd and L. Vandenberghe, "Convex Optimization" (2004), §3.2.2 and §3.2.5;
//! golden-section search, J. Kiefer, "Sequential minimax search for a maximum", Proc. AMS 4
//! (1953); closest points of two segments, C. Ericson, "Real-Time Collision Detection" (2005),
//! §5.1.9; a line and a cylinder, elementary (a quadratic in the ray parameter).

use crate::profile::CutterShape;
use crate::tridexel::section_radius;
use pathcraft_geom::Vec3;

/// Most steps of one search: golden section shrinks its bracket by 0.618 a step, bisection by
/// half, so 200 steps reach 1e-7 mm on any move shorter than 1e30 mm.
pub(crate) const STEPS: usize = 200;

/// A ray of the lattice: `o + s·d`, `d` a unit vector, its extent through the lattice
/// `[lo, hi]` (mm along it).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ray {
    pub o: Vec3,
    pub d: Vec3,
    pub lo: f64,
    pub hi: f64,
}

impl Ray {
    pub fn at(&self, s: f64) -> Vec3 {
        self.o + self.d * s
    }
}

/// The minimum of a unimodal `f` on `[l, h]` by golden section, stopping when the bracket is
/// shorter than `acc / scale` or after [`STEPS`]; returns where.
pub(crate) fn golden(l: f64, h: f64, scale: f64, acc: f64, f: &dyn Fn(f64) -> f64) -> f64 {
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut l, mut h) = (l, h);
    let mut x1 = h - phi * (h - l);
    let mut x2 = l + phi * (h - l);
    let (mut f1, mut f2) = (f(x1), f(x2));
    for _ in 0..STEPS {
        if (h - l) * scale < acc {
            break;
        }
        if f1 <= f2 {
            h = x2;
            x2 = x1;
            f2 = f1;
            x1 = h - phi * (h - l);
            f1 = f(x1);
        } else {
            l = x1;
            x1 = x2;
            f1 = f2;
            x2 = l + phi * (h - l);
            f2 = f(x2);
        }
    }
    0.5 * (l + h)
}

/// The point between `out` (where `inside` fails) and `inn` (where it holds) where it starts to
/// hold, to `acc / scale`, at most [`STEPS`] halvings; the outer end of the last bracket.
pub(crate) fn bisect(
    out: f64,
    inn: f64,
    scale: f64,
    acc: f64,
    inside: &dyn Fn(f64) -> bool,
) -> f64 {
    bracket(out, inn, scale, acc, inside).0
}

/// [`bisect`]'s last bracket, `(outer, inner)`: `inside` fails at the outer end and holds at the
/// inner one. A search after it runs between the inner ends, where what it searches is
/// defined: at an outer end the cutter just misses the ray, and a golden search that ties on a
/// flat stretch (it keeps the left part) would run into that end and miss the stretch (review
/// of #601).
pub(crate) fn bracket(
    out: f64,
    inn: f64,
    scale: f64,
    acc: f64,
    inside: &dyn Fn(f64) -> bool,
) -> (f64, f64) {
    let (mut o, mut n) = (out, inn);
    for _ in 0..STEPS {
        if (n - o).abs() * scale < acc {
            break;
        }
        let m = 0.5 * (o + n);
        if inside(m) {
            n = m;
        } else {
            o = m;
        }
    }
    (o, n)
}

/// The interval of `s` on `ray` where the cutter with its tip at `p` and axis `u` holds the
/// ray's point, within the ray's extent; `F`'s minimum on it as well (`+∞`: no point of the
/// extent lies on the cutter's side of its tip).
fn at_tip(
    c: &CutterShape,
    u: Vec3,
    p: Vec3,
    ray: &Ray,
    cap: f64,
    acc: f64,
) -> (f64, Option<(f64, f64)>) {
    let w = ray.o - p;
    let (h0, du) = (w.dot(u), ray.d.dot(u));
    // The side h ≥ 0 within the extent.
    let (mut sa, mut sb) = (ray.lo, ray.hi);
    if du > 0.0 {
        sa = sa.max(-h0 / du);
    } else if du < 0.0 {
        sb = sb.min(-h0 / du);
    } else if h0 < 0.0 {
        return (f64::INFINITY, None);
    }
    // And the side h ≤ cap (a necked tool's flutes, #41; an infinite cap changes nothing).
    if cap.is_finite() {
        if du > 0.0 {
            sb = sb.min((cap - h0) / du);
        } else if du < 0.0 {
            sa = sa.max((cap - h0) / du);
        } else if h0 > cap {
            return (f64::INFINITY, None);
        }
    }
    if sa.is_nan() || sb.is_nan() || sa > sb {
        return (f64::INFINITY, None);
    }
    let f = |s: f64| {
        let q = w + ray.d * s;
        let h = q.dot(u);
        let radial = (q - u * h).length();
        radial - section_radius(c, h.max(0.0)).unwrap_or(f64::NEG_INFINITY)
    };
    let sm = golden(sa, sb, 1.0, acc, &f);
    let fm = f(sm).min(f(sa)).min(f(sb));
    if fm > 0.0 {
        return (fm, None);
    }
    let sm = if f(sa) <= 0.0 {
        sa
    } else if f(sb) <= 0.0 {
        sb
    } else {
        sm
    };
    let sl = if f(sa) <= 0.0 {
        sa
    } else {
        bisect(sa, sm, 1.0, acc, &|s| f(s) <= 0.0)
    };
    let sr = if f(sb) <= 0.0 {
        sb
    } else {
        bisect(sb, sm, 1.0, acc, &|s| f(s) <= 0.0)
    };
    (fm, Some((sl, sr)))
}

/// How small the sine (along) or the cosine (across) of the angle between a ray's direction
/// and the tool axis may be for the ray to be taken as along or across the axis: the forward
/// kinematics' rounding of a quarter turn (about 1e-16), not a tolerance on motion. Both bound
/// the angle itself by 1e-12 rad. A ray taken as along the axis has its distance from the
/// cutter's axis measured at the middle of its extent, so the angle moves its points by at
/// most half the extent times 1e-12, far less than `sweep_search_mm` on any stock the oracle
/// accepts. (A bound on `1 − |cos|` would let the angle reach √(2e-12) ≈ 1.4e-6 rad: review
/// of #601, B1.)
const ALIGNED: f64 = 1e-12;

/// The interval of `s` on `ray` that the cutter `c` with the fixed axis `u` (a unit vector)
/// sweeps while its tip moves from `a` to `b` (module docs); `None` when it misses the ray's
/// extent. A ray along or across `u` (every lattice ray when `u` is a lattice direction, as at
/// the 90° indices of a fourth axis) has a closed form at each tip position and needs only the
/// searches along the move ([`along_axis`], [`across_axis`]); any other takes the nested
/// searches ([`chord_general`]).
pub(crate) fn chord(
    c: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
    ray: &Ray,
    acc: f64,
) -> Option<(f64, f64)> {
    chord_capped(c, u, a, b, ray, f64::INFINITY, acc)
}

/// [`chord`] for the cutter cut off `cap` above its tip along `u` (a necked tool's flutes,
/// #41). The half-space `h ≤ cap` is convex, so the module docs' argument holds for the cut
/// cutter too: each search runs on the slab `0 ≤ h ≤ cap` instead of the side `h ≥ 0`. An
/// infinite `cap` is [`chord`] itself.
pub(crate) fn chord_capped(
    c: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
    ray: &Ray,
    cap: f64,
    acc: f64,
) -> Option<(f64, f64)> {
    if ray.lo.is_nan() || ray.hi.is_nan() || ray.lo > ray.hi {
        return None;
    }
    let flat = |p: Vec3| p - u * p.dot(u);
    let (r0, r1) = (ray.at(ray.lo), ray.at(ray.hi));
    if segment_distance(flat(a), flat(b), flat(r0), flat(r1)) > c.radius() {
        return None;
    }
    let du = ray.d.dot(u);
    if ray.d.cross(u).length() <= ALIGNED {
        along_axis(c, u, a, b, ray, du.signum(), cap, acc)
    } else if du.abs() <= ALIGNED {
        across_axis(c, u, a, b, ray, cap, acc)
    } else {
        chord_general(c, u, a, b, ray, cap, acc)
    }
}

/// The lowest height above the tip at which the cutter's section reaches `rad` across its axis
/// (the inverse of `section_radius`, convex and nondecreasing in `rad`); `None` beyond the
/// radius.
fn lowest(c: &CutterShape, rad: f64) -> Option<f64> {
    let r = c.radius();
    if rad.is_nan() || rad > r {
        return None;
    }
    if let Some(k) = c.cone() {
        return Some(if rad <= k.tip {
            0.0
        } else {
            (rad - k.tip) / k.tan
        });
    }
    let corner = c.corner().unwrap_or(0.0);
    let inner = r - corner;
    if rad <= inner {
        return Some(0.0);
    }
    let x = rad - inner;
    Some(corner - (corner * corner - x * x).max(0.0).sqrt())
}

/// A ray along the tool axis (`sign` = ±1 its direction to `u`): at the tip `p` the cutter
/// holds the ray from `lowest(radial)` above the tip on, without end, `radial` the ray's
/// distance from the cutter's axis. `radial` is convex along the move and `lowest` convex and
/// nondecreasing, so the near end is convex along the move: one search, the far end the extent.
#[allow(clippy::too_many_arguments)]
fn along_axis(
    c: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
    ray: &Ray,
    sign: f64,
    cap: f64,
    acc: f64,
) -> Option<(f64, f64)> {
    let e = b - a;
    let len = e.length().max(acc);
    let tip = |t: f64| a + e * t;
    let flat = |p: Vec3| p - u * p.dot(u);
    // The ray's distance from the cutter's axis, taken at the middle of its extent (`ALIGNED`).
    let mid = ray.at(0.5 * (ray.lo + ray.hi));
    let rad = |t: f64| flat(mid - tip(t)).length();
    // Cut off at `cap`, the cutter reaches the ray only within its section there.
    let r = if cap.is_finite() {
        c.radius().min(section_radius(c, cap)?)
    } else {
        c.radius()
    };
    let tm = golden(0.0, 1.0, len, acc, &rad);
    let tm = [0.0, 1.0, tm]
        .into_iter()
        .min_by(|x, y| rad(*x).total_cmp(&rad(*y)))
        .unwrap_or(tm);
    if rad(tm) > r {
        return None;
    }
    let (tl, tli) = if rad(0.0) <= r {
        (0.0, 0.0)
    } else {
        bracket(0.0, tm, len, acc, &|t| rad(t) <= r)
    };
    let (tr, tri) = if rad(1.0) <= r {
        (1.0, 1.0)
    } else {
        bracket(1.0, tm, len, acc, &|t| rad(t) <= r)
    };
    // The cutter's near end along the ray: s with sign·s = (p − o)·u + lowest, i.e.
    // s = sign·((p − o)·u + lowest); with sign −1 the far end of the ray's extent is the start.
    let near = |t: f64| match lowest(c, rad(t)) {
        Some(h) => (tip(t) - ray.o).dot(u) + h,
        None => f64::INFINITY,
    };
    let tn = golden(tli, tri, len, acc, &near);
    let n = near(tl)
        .min(near(tr))
        .min(near(tli))
        .min(near(tri))
        .min(near(tn))
        .min(near(tm));
    if !n.is_finite() {
        return None;
    }
    // The far end: without a cap the ray's extent; with one the highest cap over the stretch
    // (affine along the move, so at an end of it; the outer ends never make it short).
    let far = if cap.is_finite() {
        [tl, tr, tli, tri]
            .into_iter()
            .map(|t| (tip(t) - ray.o).dot(u) + cap)
            .fold(f64::NEG_INFINITY, f64::max)
    } else {
        f64::INFINITY
    };
    let (lo, hi) = if sign > 0.0 {
        (n.max(ray.lo), far.min(ray.hi))
    } else {
        ((-far).max(ray.lo), (-n).min(ray.hi))
    };
    (lo <= hi).then_some((lo, hi))
}

/// A ray across the tool axis: at the tip `p` its height above the tip `h` is the same all
/// along it, and the cutter holds the chord of the disc of radius `section(h)` (the +Z path's
/// X and Y rays, `crate::tridexel::line_chord`, in the frame of `u`). The stretch of the move
/// whose disc reaches the ray is an interval (`section − distance` is concave), and the chord's
/// ends are convex and concave along it.
fn across_axis(
    c: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
    ray: &Ray,
    cap: f64,
    acc: f64,
) -> Option<(f64, f64)> {
    let e = b - a;
    let len = e.length().max(acc);
    let tip = |t: f64| a + e * t;
    let h = |t: f64| (ray.o - tip(t)).dot(u);
    let d = ray.d - u * ray.d.dot(u);
    let d = d * (1.0 / d.length());
    // At the tip p: the ray's point nearest the cutter's axis and its distance.
    let near = |t: f64| {
        let w = ray.o - tip(t);
        let w = w - u * w.dot(u);
        let s = -w.dot(d);
        (s, (w + d * s).length())
    };
    let sec = |t: f64| section_radius(c, h(t)).unwrap_or(f64::NEG_INFINITY);
    // The stretch with the ray on the cutter's side of its tip: h(t) ≥ 0, affine.
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let slope = -e.dot(u);
    let h0 = h(0.0);
    if slope == 0.0 {
        if h0 < 0.0 {
            return None;
        }
    } else {
        let tz = -h0 / slope;
        if slope > 0.0 {
            t0 = t0.max(tz);
        } else {
            t1 = t1.min(tz);
        }
    }
    // And h(t) ≤ cap (a necked tool's flutes, #41).
    if cap.is_finite() {
        if slope == 0.0 {
            if h0 > cap {
                return None;
            }
        } else {
            let tc = (cap - h0) / slope;
            if slope > 0.0 {
                t1 = t1.min(tc);
            } else {
                t0 = t0.max(tc);
            }
        }
    }
    if t0.is_nan() || t1.is_nan() || t0 > t1 {
        return None;
    }
    let g = |t: f64| sec(t) - near(t).1;
    let tm = golden(t0, t1, len, acc, &|t| -g(t));
    let tm = [t0, t1, tm]
        .into_iter()
        .max_by(|x, y| g(*x).total_cmp(&g(*y)))
        .unwrap_or(tm);
    if g(tm) < 0.0 {
        return None;
    }
    let (tl, tli) = if g(t0) >= 0.0 {
        (t0, t0)
    } else {
        bracket(t0, tm, len, acc, &|t| g(t) >= 0.0)
    };
    let (tr, tri) = if g(t1) >= 0.0 {
        (t1, t1)
    } else {
        bracket(t1, tm, len, acc, &|t| g(t) >= 0.0)
    };
    let half = |t: f64| {
        let (st, dt) = (sec(t), near(t).1);
        if st < dt {
            f64::NAN
        } else {
            (st * st - dt * dt).sqrt()
        }
    };
    let lo = |t: f64| {
        let v = near(t).0 - half(t);
        if v.is_nan() { f64::INFINITY } else { v }
    };
    let hi = |t: f64| {
        let v = near(t).0 + half(t);
        if v.is_nan() { f64::NEG_INFINITY } else { v }
    };
    let tlo = golden(tli, tri, len, acc, &lo);
    let thi = golden(tli, tri, len, acc, &|t| -hi(t));
    let l = [tl, tr, tli, tri, tlo, tm]
        .into_iter()
        .map(lo)
        .fold(f64::INFINITY, f64::min)
        .max(ray.lo);
    let r = [tl, tr, tli, tri, thi, tm]
        .into_iter()
        .map(hi)
        .fold(f64::NEG_INFINITY, f64::max)
        .min(ray.hi);
    (l <= r && l.is_finite() && r.is_finite()).then_some((l, r))
}

/// The nested searches of the module docs, for a ray at any angle to `u`.
fn chord_general(
    c: &CutterShape,
    u: Vec3,
    a: Vec3,
    b: Vec3,
    ray: &Ray,
    cap: f64,
    acc: f64,
) -> Option<(f64, f64)> {
    if ray.lo.is_nan() || ray.hi.is_nan() || ray.lo > ray.hi {
        return None;
    }
    // A quick miss: in the plane across u the cutter lies within its radius of its axis, so the
    // ray's piece there must come within the radius of the tip's track.
    let flat = |p: Vec3| p - u * p.dot(u);
    let (r0, r1) = (ray.at(ray.lo), ray.at(ray.hi));
    if segment_distance(flat(a), flat(b), flat(r0), flat(r1)) > c.radius() {
        return None;
    }
    let e = b - a;
    let len = e.length();
    if !len.is_finite() {
        return None;
    }
    let tip = |t: f64| a + e * t;
    if len == 0.0 {
        return at_tip(c, u, a, ray, cap, acc).1;
    }
    // The stretch of the move whose tip has part of the extent on its side h ≥ 0:
    // h0(t) + max(lo·du, hi·du) ≥ 0, affine in t.
    let du = ray.d.dot(u);
    let reach = (ray.lo * du).max(ray.hi * du);
    let h0 = |t: f64| (ray.o - tip(t)).dot(u);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let slope = -e.dot(u);
    let base = h0(0.0) + reach;
    if slope == 0.0 {
        if base < 0.0 {
            return None;
        }
    } else {
        let tz = -base / slope;
        if slope > 0.0 {
            t0 = t0.max(tz);
        } else {
            t1 = t1.min(tz);
        }
    }
    // And part of it on the side h ≤ cap (a necked tool's flutes, #41):
    // h0(t) + min(lo·du, hi·du) ≤ cap, affine in t.
    if cap.is_finite() {
        let base = h0(0.0) + (ray.lo * du).min(ray.hi * du) - cap;
        if slope == 0.0 {
            if base > 0.0 {
                return None;
            }
        } else {
            let tc = -base / slope;
            if slope > 0.0 {
                t1 = t1.min(tc);
            } else {
                t0 = t0.max(tc);
            }
        }
    }
    if t0.is_nan() || t1.is_nan() || t0 > t1 {
        return None;
    }
    let m = |t: f64| at_tip(c, u, tip(t), ray, cap, acc).0;
    let tm = golden(t0, t1, len, acc, &m);
    let (mt0, mt1, mtm) = (m(t0), m(t1), m(tm));
    if mt0.min(mt1).min(mtm) > 0.0 {
        return None;
    }
    let tm = if mt0 <= 0.0 {
        t0
    } else if mt1 <= 0.0 {
        t1
    } else {
        tm
    };
    let (tl, tli) = if mt0 <= 0.0 {
        (t0, t0)
    } else {
        bracket(t0, tm, len, acc, &|t| m(t) <= 0.0)
    };
    let (tr, tri) = if mt1 <= 0.0 {
        (t1, t1)
    } else {
        bracket(t1, tm, len, acc, &|t| m(t) <= 0.0)
    };
    // The entry is convex and the exit concave over the stretch, searched between its inner
    // ends (`bracket`); an outer end just outside it has no interval and does not count.
    let lo = |t: f64| {
        at_tip(c, u, tip(t), ray, cap, acc)
            .1
            .map_or(ray.hi, |i| i.0)
    };
    let hi = |t: f64| {
        at_tip(c, u, tip(t), ray, cap, acc)
            .1
            .map_or(ray.lo, |i| i.1)
    };
    let tlo = golden(tli, tri, len, acc, &lo);
    let thi = golden(tli, tri, len, acc, &|t| -hi(t));
    let s_lo = [tl, tr, tli, tri, tlo, tm]
        .into_iter()
        .map(lo)
        .fold(f64::INFINITY, f64::min);
    let s_hi = [tl, tr, tli, tri, thi, tm]
        .into_iter()
        .map(hi)
        .fold(f64::NEG_INFINITY, f64::max);
    (s_lo <= s_hi && s_lo.is_finite() && s_hi.is_finite()).then_some((s_lo, s_hi))
}

/// The distance between the segments `p0 p1` and `q0 q1` (Ericson §5.1.9).
pub(crate) fn segment_distance(p0: Vec3, p1: Vec3, q0: Vec3, q1: Vec3) -> f64 {
    let (d1, d2, r) = (p1 - p0, q1 - q0, p0 - q0);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t) = if a <= 1e-300 && e <= 1e-300 {
        (0.0, 0.0)
    } else if a <= 1e-300 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-300 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom > 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    ((p0 + d1 * s) - (q0 + d2 * t)).length()
}

/// The interval of `s` where `o + s·d` (`d` a unit vector) lies in the solid cylinder of
/// radius `r` about the segment from `base` along the unit `axis` for `length`.
pub(crate) fn line_cylinder(
    o: Vec3,
    d: Vec3,
    base: Vec3,
    axis: Vec3,
    r: f64,
    length: f64,
) -> Option<(f64, f64)> {
    let w = o - base;
    let (wa, da) = (w.dot(axis), d.dot(axis));
    // Between the end faces: 0 ≤ wa + s·da ≤ length.
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    if da == 0.0 {
        if !(0.0..=length).contains(&wa) {
            return None;
        }
    } else {
        let (s0, s1) = (-wa / da, (length - wa) / da);
        lo = s0.min(s1);
        hi = s0.max(s1);
    }
    // Within the radius: |wp + s·dp|² ≤ r².
    let (wp, dp) = (w - axis * wa, d - axis * da);
    let qa = dp.dot(dp);
    let qb = 2.0 * wp.dot(dp);
    let qc = wp.dot(wp) - r * r;
    if qa <= 1e-300 {
        if qc > 0.0 {
            return None;
        }
    } else {
        let disc = qb * qb - 4.0 * qa * qc;
        if disc < 0.0 {
            return None;
        }
        let sq = disc.sqrt();
        lo = lo.max((-qb - sq) / (2.0 * qa));
        hi = hi.min((-qb + sq) / (2.0 * qa));
    }
    (lo <= hi && lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tridexel::line_chord;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// How closely two sweeps of the same chord must agree in these tests (mm): a test-only
    /// constant, no tolerance of the oracle. Each search stops at `sweep_search_mm` (1e-7 mm)
    /// of travel along the move, but a chord's end moves faster than the tip near tangency (the
    /// end is a square root of the clearance, whose slope grows without bound there), a
    /// bisection returns the outer end of its bracket, and the nested searches add their
    /// errors; on these moves and rays the ends differ by under 1e-6 mm.
    const AGREE: f64 = 2e-6;

    /// A ray along the tool axis is taken as along it only within an angle of `ALIGNED` (review
    /// of #601, B1): a flat cutter of radius 3 with its tip at z 450, the stock from z 440 to
    /// 460 far from z = 0, and a Z ray 2e-4 mm inside the cutter's edge. At every tilt of the
    /// axis from 0 to 1.5e-6 rad, just inside and outside the threshold included, the cutter
    /// holds the ray from about its tip up. Before the fix the closed form took 1.3e-6 rad as
    /// along the axis, measured the ray at z = 0, and missed it.
    #[test]
    fn a_ray_is_along_the_axis_only_within_the_threshold() {
        let c = CutterShape::Flat {
            radius: 3.0,
            flute_length: 20.0,
            shank_radius: 3.0,
        };
        let ray = Ray {
            o: v(3.0 - 2e-4, 0.0, 0.0),
            d: v(0.0, 0.0, 1.0),
            lo: 440.0,
            hi: 460.0,
        };
        let tip = v(0.0, 0.0, 450.0);
        for theta in [0.0, 0.9e-12, 1.1e-12, 1e-9, 1.3e-6, 1.5e-6] {
            let u = v(
                pathcraft_geom::m::sin(theta),
                0.0,
                pathcraft_geom::m::cos(theta),
            );
            let got = chord(&c, u, tip, tip, &ray, 1e-7);
            let Some((lo, hi)) = got else {
                panic!("{theta}: the cutter misses the ray");
            };
            assert!((lo - 450.0).abs() < 1e-5 && hi == 460.0, "{theta}: {got:?}");
        }
    }

    fn cutters() -> Vec<CutterShape> {
        vec![
            CutterShape::Flat {
                radius: 3.0,
                flute_length: 20.0,
                shank_radius: 3.0,
            },
            CutterShape::Ball {
                radius: 3.0,
                flute_length: 20.0,
                shank_radius: 3.0,
            },
            CutterShape::Bull {
                radius: 3.0,
                corner: 1.0,
                flute_length: 20.0,
                shank_radius: 3.0,
            },
        ]
    }

    /// At u = +Z the general sweep is the +Z path's: X rays against `line_chord` on plunges,
    /// horizontal and slanted moves, both through the closed form across the axis and through
    /// the nested searches, within `sweep_search_mm` (1e-7 mm) plus f64 rounding.
    #[test]
    fn the_general_sweep_at_plus_z_is_the_plus_z_path() {
        let z = v(0.0, 0.0, 1.0);
        let moves = [
            (v(0.0, 0.0, -2.0), v(10.0, 0.0, -2.0)),
            (v(0.0, 0.0, 5.0), v(0.0, 0.0, -3.0)),
            (v(-4.0, 1.5, 2.0), v(6.0, -2.0, -1.5)),
            (v(3.0, -1.0, -1.0), v(-2.0, 4.0, 1.0)),
        ];
        for c in cutters() {
            for (a, b) in moves {
                for (y0, z0) in [
                    (0.0, -1.0),
                    (1.2, 0.3),
                    (-2.5, -0.4),
                    (2.9, 1.0),
                    (0.4, -2.9),
                ] {
                    let ray = Ray {
                        o: v(0.0, y0, z0),
                        d: v(1.0, 0.0, 0.0),
                        lo: -100.0,
                        hi: 100.0,
                    };
                    let want = line_chord(&c, a, b, y0, z0);
                    let nested = chord_general(&c, z, a, b, &ray, f64::INFINITY, 1e-7);
                    let got = chord(&c, z, a, b, &ray, 1e-7);
                    for g in [got, nested] {
                        match (want, g) {
                            (None, None) => {}
                            (Some(w), Some(g)) => {
                                assert!(
                                    (w.0 - g.0).abs() < AGREE && (w.1 - g.1).abs() < AGREE,
                                    "{c:?} {a} {b} ({y0}, {z0}): {w:?} vs {g:?}"
                                );
                            }
                            (w, g) => panic!("{c:?} {a} {b} ({y0}, {z0}): {w:?} vs {g:?}"),
                        }
                    }
                }
            }
        }
    }

    /// The cutter's unbounded side: a ray along u from inside the cutter runs to the end of its
    /// extent; a ray at 45° to u crosses the flank in a bounded chord, the side h ≥ 0 cut off.
    #[test]
    fn the_unbounded_side_is_clipped_and_a_slanted_ray_is_bounded() {
        let c = CutterShape::Flat {
            radius: 3.0,
            flute_length: 20.0,
            shank_radius: 3.0,
        };
        let u = v(0.0, 0.0, 1.0);
        let up = Ray {
            o: v(1.0, 0.0, 0.0),
            d: u,
            lo: -10.0,
            hi: 20.0,
        };
        let i = chord(&c, u, Vec3::ZERO, Vec3::ZERO, &up, 1e-7).expect("a chord");
        assert!(i.0.abs() < 1e-6 && (i.1 - 20.0).abs() < 1e-12, "{i:?}");
        let r2 = std::f64::consts::SQRT_2;
        let slant = Ray {
            o: v(0.0, 0.0, 5.0),
            d: v(1.0 / r2, 0.0, 1.0 / r2),
            lo: -100.0,
            hi: 100.0,
        };
        let i = chord(&c, u, Vec3::ZERO, Vec3::ZERO, &slant, 1e-7).expect("a chord");
        assert!(
            (i.0 + 3.0 * r2).abs() < 1e-6 && (i.1 - 3.0 * r2).abs() < 1e-6,
            "{i:?}"
        );
        // Below the tip along the slanted ray: the side h ≥ 0 is where it begins.
        let low = Ray {
            o: v(0.0, 0.0, 1.0),
            ..slant
        };
        let i = chord(&c, u, Vec3::ZERO, Vec3::ZERO, &low, 1e-7).expect("a chord");
        assert!(
            (i.0 + r2).abs() < 1e-6 && (i.1 - 3.0 * r2).abs() < 1e-6,
            "{i:?}"
        );
    }

    /// The closed forms for rays along and across the tool axis are the nested searches': at
    /// u = +Y (a fourth axis at 90°) X, Y and Z rays against `chord_general`, for every cutter
    /// and several moves, within `sweep_search_mm` plus rounding.
    #[test]
    fn the_aligned_forms_are_the_nested_searches() {
        let u = v(0.0, 1.0, 0.0);
        let moves = [
            (v(-5.0, 7.0, 0.0), v(45.0, 7.0, 0.0)),
            (v(2.0, 9.0, 1.0), v(2.0, 6.0, 1.0)),
            (v(-1.0, 8.0, -2.0), v(6.0, 6.5, 2.5)),
            (v(3.0, 8.5, 0.5), v(3.0, 8.5, 0.5)),
        ];
        let rays = [
            Ray {
                o: v(0.0, 8.0, 0.4),
                d: v(1.0, 0.0, 0.0),
                lo: -10.0,
                hi: 50.0,
            },
            Ray {
                o: v(0.0, 9.5, -2.2),
                d: v(1.0, 0.0, 0.0),
                lo: -10.0,
                hi: 50.0,
            },
            Ray {
                o: v(2.5, 0.0, 0.7),
                d: v(0.0, 1.0, 0.0),
                lo: -10.0,
                hi: 10.0,
            },
            Ray {
                o: v(3.1, 0.0, -1.9),
                d: v(0.0, -1.0, 0.0),
                lo: -10.0,
                hi: 10.0,
            },
            Ray {
                o: v(4.0, 7.5, 0.0),
                d: v(0.0, 0.0, 1.0),
                lo: -10.0,
                hi: 10.0,
            },
            Ray {
                o: v(1.2, 9.2, 0.0),
                d: v(0.0, 0.0, 1.0),
                lo: -10.0,
                hi: 10.0,
            },
        ];
        for c in cutters() {
            for (a, b) in moves {
                for ray in &rays {
                    let fast = chord(&c, u, a, b, ray, 1e-7);
                    let nested = chord_general(&c, u, a, b, ray, f64::INFINITY, 1e-7);
                    match (fast, nested) {
                        (None, None) => {}
                        (Some(f), Some(n)) => assert!(
                            (f.0 - n.0).abs() < AGREE && (f.1 - n.1).abs() < AGREE,
                            "{c:?} {a} {b} {ray:?}: {f:?} vs {n:?}"
                        ),
                        (f, n) => panic!("{c:?} {a} {b} {ray:?}: {f:?} vs {n:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_and_a_cylinder() {
        let x = v(1.0, 0.0, 0.0);
        // Across the axis through it: the diameter.
        let i = line_cylinder(
            v(5.0, 0.0, -20.0),
            v(0.0, 0.0, 1.0),
            Vec3::ZERO,
            x,
            4.0,
            10.0,
        )
        .expect("a chord");
        assert!(
            (i.0 - 16.0).abs() < 1e-12 && (i.1 - 24.0).abs() < 1e-12,
            "{i:?}"
        );
        // Along the axis: the length; beyond the end: nothing; outside the radius: nothing.
        let i = line_cylinder(v(-3.0, 1.0, 1.0), x, Vec3::ZERO, x, 4.0, 10.0).expect("a chord");
        assert!(
            (i.0 - 3.0).abs() < 1e-12 && (i.1 - 13.0).abs() < 1e-12,
            "{i:?}"
        );
        assert!(
            line_cylinder(
                v(12.0, 0.0, -20.0),
                v(0.0, 0.0, 1.0),
                Vec3::ZERO,
                x,
                4.0,
                10.0
            )
            .is_none()
        );
        assert!(
            line_cylinder(
                v(5.0, 4.5, -20.0),
                v(0.0, 0.0, 1.0),
                Vec3::ZERO,
                x,
                4.0,
                10.0
            )
            .is_none()
        );
    }

    #[test]
    fn segment_distances() {
        let d = segment_distance(
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.5, 2.0, 0.0),
            v(0.5, 3.0, 0.0),
        );
        assert!((d - 2.0).abs() < 1e-12);
        let d = segment_distance(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 0.0),
            v(3.0, 4.0, 0.0),
            v(3.0, 4.0, 0.0),
        );
        assert!((d - 5.0).abs() < 1e-12);
    }
}
