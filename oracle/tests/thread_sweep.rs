//! Analytic tests of the thread mill's sweep (docs/oracle.md §2c, proposed for M5.42), against
//! a placeholder thread-mill profile built here until M5.43's cutter is wired in. Each test
//! compares `oracle::thread` with an independent computation:
//! * the helix intervals of the tool's convex pieces, against the set `{h : R(h) ≥ ρ}` read
//!   straight off the tool's non-monotonic profile, sampled densely along the helix;
//! * a plain arc's groove volume, against Pappus's theorem;
//! * the tool's depth, as the distance to its whole section, against the largest depth over
//!   its pieces, with the inside-corner rule.

use pathcraft_geom::m;
use pathcraft_oracle::thread::Crest;
use pathcraft_oracle::thread::Helix;
use pathcraft_oracle::thread::Piece;
use pathcraft_oracle::thread::helix_intervals;
use pathcraft_oracle::thread::piece_depth;
use pathcraft_oracle::thread::section_depth;
use std::f64::consts::PI;
use std::f64::consts::TAU;

/// A placeholder thread mill (M5.43's fields): teeth of crest radius `rc_max` with 60° flanks
/// from a root radius `r_root`, a flat crest `flat` or a rounded crest of radius `crest_r`,
/// `teeth` teeth `pitch` apart (the lowest at the tip), on a neck of radius `rn` up to `h_top`.
#[derive(Clone, Copy, Debug)]
struct Mill {
    rc_max: f64,
    r_root: f64,
    flat: f64,
    crest_r: f64,
    teeth: usize,
    pitch: f64,
    rn: f64,
    h_top: f64,
}

const TAN30: f64 = 0.577_350_269_189_625_8;

impl Mill {
    /// The tooth's axial width at its root.
    fn width(&self) -> f64 {
        let depth = self.rc_max - self.r_root;
        if self.crest_r > 0.0 {
            // The crest circle (centre at rc_max − crest_r) is tangent to both flanks at ±60°.
            let tx = self.rc_max - 0.5 * self.crest_r;
            2.0 * ((tx - self.r_root) * TAN30 + 0.75f64.sqrt() * self.crest_r)
        } else {
            2.0 * depth * TAN30 + self.flat
        }
    }

    /// The right half-profile of the tooth whose bottom is at `z0`, from `(r_root, z0)` up to
    /// `(r_root, z0 + width)`. A rounded crest is 48 chords of its 120° arc.
    fn tooth_profile(&self, z0: f64) -> Vec<(f64, f64)> {
        let w = self.width();
        let zm = z0 + 0.5 * w;
        let mut p = vec![(self.r_root, z0)];
        if self.crest_r > 0.0 {
            let c = self.rc_max - self.crest_r;
            for i in 0..=48 {
                let th = (-60.0 + 120.0 * i as f64 / 48.0) * PI / 180.0;
                p.push((
                    c + self.crest_r * m::cos(th),
                    zm + self.crest_r * m::sin(th),
                ));
            }
        } else {
            let h1 = (self.rc_max - self.r_root) * TAN30;
            p.push((self.rc_max, z0 + h1));
            p.push((self.rc_max, z0 + h1 + self.flat));
        }
        p.push((self.r_root, z0 + w));
        p
    }

    fn tooth_bottoms(&self) -> Vec<f64> {
        (0..self.teeth).map(|i| i as f64 * self.pitch).collect()
    }

    /// The tool's right profile from the tip to the neck's top, as one polyline.
    fn right_profile(&self) -> Vec<(f64, f64)> {
        let mut p: Vec<(f64, f64)> = Vec::new();
        for z0 in self.tooth_bottoms() {
            // The neck shows between two teeth that do not touch.
            if let Some(&(_, z)) = p.last()
                && z < z0 - 1e-12
            {
                p.push((self.rn, z));
                p.push((self.rn, z0));
            }
            p.extend(self.tooth_profile(z0));
        }
        if let Some(&(_, z)) = p.last() {
            p.push((self.rn, z));
        }
        p.push((self.rn, self.h_top));
        p.dedup();
        p
    }

    /// The tool's full meridian section (both sides of the axis), counter-clockwise.
    fn section(&self) -> Vec<(f64, f64)> {
        let right = self.right_profile();
        let mut poly: Vec<(f64, f64)> = Vec::new();
        for &(r, z) in &right {
            poly.push((r, z));
        }
        for &(r, z) in right.iter().rev() {
            poly.push((-r, z));
        }
        poly.dedup();
        poly
    }

    /// The convex pieces: each tooth, and the neck from the tip to its top.
    fn pieces(&self) -> Vec<Piece> {
        let mut out = Vec::new();
        for z0 in self.tooth_bottoms() {
            let prof = self.tooth_profile(z0);
            let rmax = prof.iter().map(|p| p.0).fold(0.0, f64::max);
            let first = prof.iter().position(|p| p.0 == rmax).unwrap();
            let last = prof.iter().rposition(|p| p.0 == rmax).unwrap();
            let mut bot = vec![(0.0, z0)];
            bot.extend(prof[..=first].iter().copied());
            let mut top = vec![(0.0, z0 + self.width())];
            top.extend(prof[last..].iter().rev().copied());
            out.push(Piece {
                bot,
                top,
                crest: None,
            });
        }
        out.push(self.neck());
        for p in &out {
            p.validate().unwrap();
        }
        out
    }

    fn neck(&self) -> Piece {
        Piece {
            bot: vec![(0.0, 0.0), (self.rn, 0.0)],
            top: vec![(0.0, self.h_top), (self.rn, self.h_top)],
            crest: None,
        }
    }

    /// The pieces with a rounded crest as its true arc (`Crest`), not chords.
    fn pieces_exact(&self) -> Vec<Piece> {
        if self.crest_r <= 0.0 {
            return self.pieces();
        }
        let w = self.width();
        let rho_c = self.rc_max - self.crest_r;
        let (tx, ty) = (rho_c + 0.5 * self.crest_r, 0.75f64.sqrt() * self.crest_r);
        let mut out = vec![];
        for z0 in self.tooth_bottoms() {
            let zm = z0 + 0.5 * w;
            let p = Piece {
                bot: vec![
                    (0.0, z0),
                    (self.r_root, z0),
                    (tx, zm - ty),
                    (self.rc_max, zm),
                ],
                top: vec![
                    (0.0, z0 + w),
                    (self.r_root, z0 + w),
                    (tx, zm + ty),
                    (self.rc_max, zm),
                ],
                crest: Some(Crest {
                    rho_c,
                    h_c: zm,
                    r: self.crest_r,
                    rho0: tx,
                }),
            };
            p.validate().unwrap();
            out.push(p);
        }
        out.push(self.neck());
        out
    }

    /// `{h : R(h) ≥ ρ}` with a rounded crest as its true circle: the chorded profile's set,
    /// with each tooth's arc band replaced by where the circle reaches `ρ`.
    fn occupied_exact(&self, rho: f64) -> Vec<(f64, f64)> {
        if self.crest_r <= 0.0 {
            return self.occupied(rho);
        }
        let w = self.width();
        let rho_c = self.rc_max - self.crest_r;
        let band = 0.75f64.sqrt() * self.crest_r;
        let mut out = vec![];
        for (lo, hi) in self.occupied(rho) {
            // Keep what lies outside every arc band; the bands are recomputed below.
            let mut pieces = vec![(lo, hi)];
            for z0 in self.tooth_bottoms() {
                let zm = z0 + 0.5 * w;
                let (b0, b1) = (zm - band, zm + band);
                let mut next = vec![];
                for (a, b) in pieces {
                    if b < b0 || a > b1 {
                        next.push((a, b));
                    } else {
                        if a < b0 {
                            next.push((a, b0));
                        }
                        if b > b1 {
                            next.push((b1, b));
                        }
                    }
                }
                pieces = next;
            }
            out.extend(pieces);
        }
        for z0 in self.tooth_bottoms() {
            let zm = z0 + 0.5 * w;
            if rho <= rho_c + 0.5 * self.crest_r {
                // Within the flanks' reach the whole band is tool.
                out.push((zm - band, zm + band));
            } else if rho <= self.rc_max {
                let x = rho - rho_c;
                let half = (self.crest_r * self.crest_r - x * x).max(0.0).sqrt();
                out.push((zm - half, zm + half));
            }
        }
        merge(out, 0.0)
    }

    /// `{h : R(h) ≥ ρ}` read off the right profile (independent of the pieces): each segment
    /// that is not horizontal is linear in h; a horizontal one is the single height it sits at.
    fn occupied(&self, rho: f64) -> Vec<(f64, f64)> {
        let prof = self.right_profile();
        let mut out = vec![];
        if rho <= self.rn {
            out.push((0.0, self.h_top));
        }
        for w in prof.windows(2) {
            let ((r0, z0), (r1, z1)) = (w[0], w[1]);
            if z1 == z0 {
                if r0.max(r1) >= rho {
                    out.push((z0, z0));
                }
                continue;
            }
            // r(z) linear on [z0, z1] (z1 > z0 along the profile): where r ≥ rho.
            let (zl, zh) = (z0.min(z1), z0.max(z1));
            let (rl, rh) = if z0 < z1 { (r0, r1) } else { (r1, r0) };
            let at = |z: f64| rl + (rh - rl) * (z - zl) / (zh - zl);
            let (a, b) = (at(zl) >= rho, at(zh) >= rho);
            let zc = if rh != rl {
                zl + (rho - rl) * (zh - zl) / (rh - rl)
            } else {
                zl
            };
            match (a, b) {
                (true, true) => out.push((zl, zh)),
                (true, false) => out.push((zl, zc)),
                (false, true) => out.push((zc, zh)),
                (false, false) => {}
            }
        }
        merge(out, 0.0)
    }
}

fn m_hypot(a: f64, b: f64) -> f64 {
    (a * a + b * b).sqrt()
}

/// Sorts and merges intervals that overlap or lie within `gap` of each other.
fn merge(mut v: Vec<(f64, f64)>, gap: f64) -> Vec<(f64, f64)> {
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = vec![];
    for iv in v {
        match out.last_mut() {
            Some(l) if iv.0 <= l.1 + gap => l.1 = l.1.max(iv.1),
            _ => out.push(iv),
        }
    }
    out
}

/// A deterministic generator (xorshift), so the tests need no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

fn mills() -> Vec<(&'static str, Mill)> {
    let base = Mill {
        rc_max: 2.4,
        r_root: 1.75,
        flat: 0.125,
        crest_r: 0.0,
        teeth: 1,
        pitch: 0.0,
        rn: 1.6,
        h_top: 6.0,
    };
    let round = Mill {
        flat: 0.0,
        crest_r: 0.12,
        ..base
    };
    let w = base.width();
    let wr = round.width();
    vec![
        ("single, flat crest", base),
        ("single, round crest", round),
        (
            "3 teeth with neck between, flat crest",
            Mill {
                teeth: 3,
                pitch: w + 0.4,
                ..base
            },
        ),
        (
            "3 teeth touching, round crest",
            Mill {
                teeth: 3,
                pitch: wr,
                ..round
            },
        ),
        (
            // A large crest radius on a shallow tooth: the rounding reaches the shoulder
            // corner's neighbourhood.
            "single, shallow tooth, big crest radius",
            Mill {
                r_root: 1.65,
                rc_max: 2.0,
                flat: 0.0,
                crest_r: 0.3,
                ..base
            },
        ),
    ]
}

/// Every helix interval of every piece, unioned, against the occupied set sampled every
/// `dphi` along the helix: the sampled set never leaves the exact one (the sweep is on the
/// safe side), and they agree to the motion between two samples.
#[test]
fn helix_intervals_agree_with_the_non_monotonic_profile_sampled_along_the_helix() {
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    let mut cases = 0;
    for (name, mill) in mills() {
        let pieces = mill.pieces_exact();
        let max_slope = pieces
            .iter()
            .flat_map(|p| p.bot.windows(2).chain(p.top.windows(2)))
            .map(|w| ((w[1].1 - w[0].1) / (w[1].0 - w[0].0)).abs())
            .fold(0.0, f64::max);
        for _ in 0..6 {
            let e = rng.range(0.3, 2.0);
            let lead = rng.range(0.5, 2.0);
            let turns = rng.range(0.3, 2.5);
            let dir = if rng.next() < 0.5 { -1.0 } else { 1.0 };
            let h = Helix {
                cx: rng.range(-1.0, 1.0),
                cy: rng.range(-1.0, 1.0),
                e,
                alpha0: rng.range(-PI, PI),
                sweep: dir * turns * TAU,
                z0: rng.range(-5.0, 0.0),
                k: lead / TAU * if rng.next() < 0.2 { 0.0 } else { 1.0 },
            };
            let dphi = 2e-4;
            // A crest arc's height moves like √(Δρ) near its tip (Δρ ≤ e·Δφ between samples).
            let arc = if mill.crest_r > 0.0 {
                2.0 * (2.0 * mill.crest_r * e * dphi).sqrt()
            } else {
                0.0
            };
            let tol = (h.k.abs() + e * max_slope) * dphi * 2.0 + arc + 1e-9;
            for _ in 0..4 {
                let ang = rng.range(-PI, PI);
                let dist = rng.range(0.0, e + mill.rc_max);
                let (qx, qy) = (h.cx + dist * m::cos(ang), h.cy + dist * m::sin(ang));
                let mut exact = vec![];
                for p in &pieces {
                    exact.extend(helix_intervals(p, &h, qx, qy).unwrap());
                }
                let exact = merge(exact, tol);
                let n = (h.sweep.abs() / dphi).ceil() as usize;
                let mut sampled = vec![];
                for j in 0..=n {
                    let phi = h.sweep.abs() * j as f64 / n as f64;
                    let a = h.alpha0 + h.sweep.signum() * phi;
                    let (ax, ay) = (h.cx + e * m::cos(a), h.cy + e * m::sin(a));
                    let rho = m_hypot(qx - ax, qy - ay);
                    let z = h.z0 + h.k * phi;
                    for (lo, hi) in mill.occupied_exact(rho) {
                        sampled.push((z + lo, z + hi));
                    }
                }
                // Safe side: every sampled point lies in the exact set.
                for &(lo, hi) in &sampled {
                    assert!(
                        exact.iter().any(|&(a, b)| a <= lo + 1e-9 && hi <= b + 1e-9),
                        "{name}: sampled [{lo}, {hi}] outside {exact:?} ({h:?}, column {qx}, {qy})"
                    );
                }
                // Tight: the exact set is no larger than the motion between samples allows.
                let sampled = merge(sampled, tol);
                assert_eq!(
                    exact.len(),
                    sampled.len(),
                    "{name}: {exact:?} vs {sampled:?} ({h:?}, column {qx}, {qy})"
                );
                for (x, s) in exact.iter().zip(&sampled) {
                    assert!(
                        (x.0 - s.0).abs() <= tol && (x.1 - s.1).abs() <= tol,
                        "{name}: {x:?} vs {s:?} (tol {tol}, {h:?}, column {qx}, {qy})"
                    );
                }
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 5 * 6 * 4);
}

/// A tooth carried once around a plain circle of radius `e` cuts a ring whose volume is, by
/// Pappus, `2π e` times the area of the section `{(r, h) : |r − e| ≤ R(h)}`, that is
/// `4π e ∫ R(h) dh`. The columns of a 0.02 mm grid add up to it within the digitisation bound
/// of oracle.md §3 ("Analytic: volume", `√2 · P · cell · depth`).
#[test]
fn a_tooth_around_a_circle_removes_the_pappus_volume() {
    for (name, mill) in mills().into_iter().filter(|(_, m)| m.teeth == 1) {
        let tooth = mill.pieces_exact().into_iter().next().unwrap();
        let e = 3.0;
        let h = Helix {
            cx: 0.0,
            cy: 0.0,
            e,
            alpha0: 0.3,
            sweep: TAU,
            z0: -2.0,
            k: 0.0,
        };
        // ∫ R(h) dh: the area of the tooth's right half-section (shoelace over its profile
        // closed along the axis).
        let mut prof = vec![(0.0, 0.0)];
        prof.extend(mill.tooth_profile(0.0));
        prof.push((0.0, mill.width()));
        let area = 0.5
            * prof
                .iter()
                .zip(prof.iter().cycle().skip(1))
                .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
                .sum::<f64>()
                .abs();
        let v_true = 4.0 * PI * e * area;
        let c = 0.02;
        let half = e + mill.rc_max + 0.1;
        let n = (2.0 * half / c).ceil() as i64;
        let mut v = 0.0;
        for i in 0..n {
            for j in 0..n {
                let x = -half + (i as f64 + 0.5) * c;
                let y = -half + (j as f64 + 0.5) * c;
                for (lo, hi) in helix_intervals(&tooth, &h, x, y).unwrap() {
                    v += (hi - lo) * c * c;
                }
            }
        }
        let bound = 2f64.sqrt() * (4.0 * PI * e) * c * mill.width();
        assert!(
            (v - v_true).abs() <= bound,
            "{name}: {v} vs {v_true} (bound {bound})"
        );
    }
}

/// The tool's inside corners: vertices of its counter-clockwise section where it turns
/// clockwise, with the angle of the outside wedge there.
fn inside_corners(poly: &[(f64, f64)]) -> Vec<((f64, f64), f64)> {
    let n = poly.len();
    let mut out = vec![];
    for i in 0..n {
        let a = poly[(i + n - 1) % n];
        let v = poly[i];
        let b = poly[(i + 1) % n];
        let (ux, uy) = (v.0 - a.0, v.1 - a.1);
        let (wx, wy) = (b.0 - v.0, b.1 - v.1);
        let cross = ux * wy - uy * wx;
        let dot = ux * wx + uy * wy;
        if cross < -1e-12 {
            // The turn is −θ; the outside wedge's angle is π − θ.
            let theta = m::atan2(cross.abs(), dot);
            out.push((v, PI - theta));
        }
    }
    out
}

/// The largest depth over the convex pieces never exceeds the tool's depth. Where it falls
/// short, the point lies near an inside corner: within `d / sin(α/2)` of a corner whose
/// outside wedge has the angle `α`, `d` being the tool's depth there. That is √2·d at a 90°
/// tooth-to-neck corner and 2·d where two 60° flanks meet. The rule is checked on random points
/// near every inside corner and across the section, for one tooth, several teeth (with neck
/// between and touching) and rounded crests.
#[test]
fn the_pieces_understate_the_tool_depth_only_near_an_inside_corner() {
    let mut rng = Rng(0x0c0e_ab12_3456_7891);
    for (name, mill) in mills() {
        let pieces = mill.pieces();
        let poly = mill.section();
        let corners = inside_corners(&poly);
        assert!(!corners.is_empty(), "{name}: no inside corner");
        let mut short = 0;
        let mut points = vec![];
        for &((cx, cz), _) in &corners {
            for _ in 0..4000 {
                points.push((cx + rng.range(-0.08, 0.08), cz + rng.range(-0.08, 0.08)));
            }
        }
        for _ in 0..20000 {
            points.push((
                rng.range(0.0, mill.rc_max + 0.1),
                rng.range(-0.1, mill.h_top.min(mill.pitch * mill.teeth as f64 + 2.0)),
            ));
        }
        for (r, z) in points {
            let u = section_depth(&poly, r, z);
            let m = pieces
                .iter()
                .map(|p| piece_depth(p, r, z))
                .fold(0.0, f64::max);
            assert!(
                m <= u + 1e-12,
                "{name}: pieces {m} > tool {u} at ({r}, {z})"
            );
            if u > m + 1e-9 {
                short += 1;
                assert!(
                    corners.iter().any(|&((cx, cz), alpha)| {
                        m_hypot(r - cx, z - cz) <= u / m::sin(alpha / 2.0) + 1e-9
                    }),
                    "{name}: tool {u} > pieces {m} at ({r}, {z}), far from every inside corner"
                );
            }
        }
        assert!(short > 0, "{name}: the pieces never fell short");
    }
}

/// The counterexample of oracle.md §2c: at the corner where a tooth's top meets the neck, the
/// point (r_n − 0.5d, top − 0.9d) is 0.9d deep in the tooth, 0.5d in the neck and ≈1.03d in the
/// tool.
#[test]
fn the_corner_counterexample_is_deeper_in_the_tool_than_in_any_piece() {
    let mill = mills()[0].1;
    let top = mill.width();
    let d = 0.01;
    let (r, z) = (mill.rn - 0.5 * d, top - 0.9 * d);
    let u = section_depth(&mill.section(), r, z);
    let m = mill
        .pieces()
        .iter()
        .map(|p| piece_depth(p, r, z))
        .fold(0.0, f64::max);
    assert!((m - 0.9 * d).abs() < 1e-12, "{m}");
    assert!((u - (0.25f64 + 0.81).sqrt() * d).abs() < 1e-12, "{u}");
}

/// A rounded crest is searched, not chorded: where a helix passes a column with only the crest
/// arc reaching it, the cut's lower end is certified. It lies at or below the minimum of the
/// tool's lower surface sampled every 1e-6 rad, and within 1e-5 mm of it. A crest made of 48
/// chords lies inside the arc and cuts no deeper.
#[test]
fn a_rounded_crest_is_searched_to_its_certified_bound() {
    let (_, mill) = mills()[1];
    let exact = mill.pieces_exact().into_iter().next().unwrap();
    let chorded = mill.pieces().into_iter().next().unwrap();
    let c = exact.crest.unwrap();
    let e = 2.0;
    // The column's nearest approach lies on the arc's stretch, between its start and the tip.
    for frac in [0.1, 0.5, 0.9, 0.99] {
        let d = e + c.rho0 + frac * (mill.rc_max - c.rho0);
        for k in [0.0, 1.0 / TAU, -1.5 / TAU] {
            let h = Helix {
                cx: 0.0,
                cy: 0.0,
                e,
                alpha0: -0.3,
                sweep: 0.6,
                z0: -1.0,
                k,
            };
            let got = helix_intervals(&exact, &h, d, 0.0).unwrap();
            assert_eq!(got.len(), 1, "{frac} {k}: {got:?}");
            let (lo, hi) = got[0];
            let n = 600_000;
            let (mut slo, mut shi) = (f64::INFINITY, f64::NEG_INFINITY);
            for j in 0..=n {
                let phi = 0.6 * j as f64 / n as f64;
                let a = -0.3 + phi;
                let rho = m_hypot(d - e * m::cos(a), e * m::sin(a));
                if rho <= mill.rc_max {
                    let z = -1.0 + k * phi;
                    slo = slo.min(z + exact.bot_at(rho));
                    shi = shi.max(z + exact.top_at(rho));
                }
            }
            assert!(
                lo <= slo + 1e-12 && slo - lo <= 1e-5,
                "{frac} {k}: {lo} vs {slo}"
            );
            assert!(
                hi >= shi - 1e-12 && hi - shi <= 1e-5,
                "{frac} {k}: {hi} vs {shi}"
            );
            for (clo, chi) in helix_intervals(&chorded, &h, d, 0.0).unwrap() {
                assert!(
                    clo >= lo - 1e-12 && chi <= hi + 1e-12,
                    "{frac} {k}: chords cut deeper"
                );
            }
        }
    }
}

/// The line sweep against the occupied set sampled every 5e-5 of the move: the samples never
/// leave the exact interval, and agree with it to the motion between samples. Lines in every
/// direction (level, rising, falling, vertical), past and through the column.
#[test]
fn line_intervals_agree_with_the_profile_sampled_along_the_line() {
    use pathcraft_oracle::thread::line_intervals;
    let mut rng = Rng(0x11_7e57_0042);
    for (name, mill) in mills() {
        let pieces = mill.pieces_exact();
        for case in 0..16 {
            let a = [
                rng.range(-3.0, 3.0),
                rng.range(-3.0, 3.0),
                rng.range(-4.0, 0.0),
            ];
            let mut b = [
                rng.range(-3.0, 3.0),
                rng.range(-3.0, 3.0),
                rng.range(-4.0, 0.0),
            ];
            if case % 8 == 0 {
                b[0] = a[0];
                b[1] = a[1];
            }
            if case % 8 == 1 {
                b[2] = a[2];
            }
            let (qx, qy) = (rng.range(-2.0, 2.0), rng.range(-2.0, 2.0));
            let mut exact = vec![];
            for p in &pieces {
                exact.extend(line_intervals(p, a, b, qx, qy).unwrap());
            }
            let n = 20_000;
            let len = m_hypot(b[0] - a[0], b[1] - a[1]);
            let dt = 1.0 / n as f64;
            let arc = if mill.crest_r > 0.0 {
                2.0 * (2.0 * mill.crest_r * len * dt).sqrt()
            } else {
                0.0
            };
            let tol = ((b[2] - a[2]).abs() + 2.0 * len) * dt + arc + 1e-9;
            let exact = merge(exact, tol);
            let mut sampled = vec![];
            for j in 0..=n {
                let t = j as f64 / n as f64;
                let (x, y, z) = (
                    a[0] + (b[0] - a[0]) * t,
                    a[1] + (b[1] - a[1]) * t,
                    a[2] + (b[2] - a[2]) * t,
                );
                for (lo, hi) in mill.occupied_exact(m_hypot(qx - x, qy - y)) {
                    sampled.push((z + lo, z + hi));
                }
            }
            for &(lo, hi) in &sampled {
                assert!(
                    exact
                        .iter()
                        .any(|&(e0, e1)| e0 <= lo + 1e-9 && hi <= e1 + 1e-9),
                    "{name} case {case}: sampled [{lo}, {hi}] outside {exact:?}"
                );
            }
            let sampled = merge(sampled, tol);
            assert_eq!(
                exact.len(),
                sampled.len(),
                "{name} case {case}: {exact:?} vs {sampled:?}"
            );
            for (x, s) in exact.iter().zip(&sampled) {
                assert!(
                    (x.0 - s.0).abs() <= tol && (x.1 - s.1).abs() <= tol,
                    "{name} case {case}: {x:?} vs {s:?} (tol {tol})"
                );
            }
        }
    }
}

/// Growing a piece radially by `d` moves its surfaces out by `d`: its lower and upper surface
/// at `ρ + d` are the original's at `ρ`, and it is flat inside `d`.
#[test]
fn a_radially_grown_piece_is_the_piece_shifted_out() {
    for (_, mill) in mills() {
        for p in mill.pieces_exact() {
            let d = 0.0007;
            let g = p.grown_radial(d);
            g.validate().unwrap();
            assert!((g.radius() - p.radius() - d).abs() < 1e-12);
            for i in 0..=200 {
                let rho = p.radius() * i as f64 / 200.0;
                assert!((g.bot_at(rho + d) - p.bot_at(rho)).abs() < 1e-12);
                assert!((g.top_at(rho + d) - p.top_at(rho)).abs() < 1e-12);
            }
            assert!((g.bot_at(0.5 * d) - p.bot_at(0.0)).abs() < 1e-12);
        }
    }
}
