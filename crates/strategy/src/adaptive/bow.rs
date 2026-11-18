//! A loop that turns back once it has cut: the arc of a loop's circle that meets material,
//! joined to the pass by the shortest smooth way through cleared space.
//!
//! Source: the bow-like loops of H. S. Choy and K. W. Chan, "A corner-looping based tool path
//! for pocket milling", Computer-Aided Design 35 (2003) 155–166 (a loop appended to the pass
//! that leaves it, cuts and comes back, in place of a whole circle); the way back is the
//! shortest path between two positions with given headings and a least turning radius that
//! turns one way only, an arc, a straight line and an arc (L. E. Dubins, "On curves of minimal
//! length with a constraint on average curvature, and with prescribed initial and terminal
//! positions and tangents", American Journal of Mathematics 79 (1957) 497–516; the construction
//! with the common tangent of two equal circles is S. M. LaValle, "Planning Algorithms",
//! Cambridge University Press 2006, section 15.3.1).
//!
//! **Shape.** A loop's circle has radius ρ, touches the pass at p and is travelled from p along
//! the pass's direction d, θ the turn since p. In a train of loops the tool meets material on
//! the circle's front (the crescent beyond the loop before it) and again shortly before it is
//! back at p (the cusp between the last loop's disc and the pass's own reach); between the two,
//! from a turn θ0 to a turn θ1, it runs in space that is cleared already (the walk reads the
//! two turns off the circle's engagement). A bow keeps the circle's arcs up to θ0 and from θ1,
//! so it cuts what the circle cuts, with the same engagement, and goes from the one to the
//! other the short way: an arc of the turning radius q that leaves the circle tangent to it,
//! a straight line, and an arc of q that joins the circle again, tangent to it (or ends on the
//! pass at p along d, when the tool meets nothing more).
//!
//! The way through turns the way the circle turns and by as much as the part of the circle it
//! stands for, θ1 − θ0, so a bow is tangent-continuous like the circle. It lies inside the
//! circle: its two arcs touch the circle from inside, and the line joins two points inside it.
//! The circle lies in the tool-centre zone, so the bow does. For a part of the circle that
//! turns by φ, the way through saves (ρ − q)·(φ − 2·sin(φ/2)): 1.1·(ρ − q) for a half turn,
//! 3.3·(ρ − q) for three quarters.
//!
//! **Where the circle stays.** The way through has two arcs of q, which a machine takes
//! slower than the circle (the feed on an arc is bound by the acceleration across it, v² ≤ a·q),
//! and in cleared space the circle's arc runs at feed modulation's highest scale only as far
//! as the machine reaches it. So a short part of the circle is not worth replacing: below
//! [`MIN_TURN`] the circle stays. With a half turn as the least, the cycle-time estimate of the
//! posted program (`engine::cycle_time`, a machine of 500 mm/s²) is lower with bows on each of
//! the seven test shapes of `adaptive::tests`; with a third of a turn it is higher on the slot,
//! whose circles run in cleared space for less than a half turn. A turning radius of a quarter,
//! a half or two thirds of ρ makes no difference of more than half a percent there.
//!
//! Whether the way through is free of material is not assumed: the walk measures it like any
//! move before it writes it (`walk`).

use super::path::TAU;
use pathcraft_geom::Segment;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;

/// The least turn (radians, a half turn) of a part of a loop's circle that is replaced by a
/// way through the circle.
pub(super) const MIN_TURN: f64 = m::PI;
/// The turning radius of a way through, as a share of the circle's radius.
pub(super) const TURN_SHARE: f64 = 0.25;
/// The smallest circle (mm radius) that gets a bow: the way through a smaller one saves less
/// than a tenth of a millimetre.
pub(super) const MIN_RADIUS: f64 = 0.5;
/// The largest turn (radians) of one arc of the circle a bow keeps.
const ARC_TURN: f64 = m::PI / 2.0;
/// An arc or line shorter than this (mm) is left out.
const MIN_LEN: f64 = 1e-6;

/// The circle of a loop: through `p`, tangent there to the unit direction `d`, of radius
/// `radius`, its centre on the left of `d` when `side` is 1 and on the right when −1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Loop {
    pub p: Vec2,
    pub d: Vec2,
    pub side: f64,
    pub radius: f64,
}

/// `v` turned by `angle` (counter-clockwise for a positive one).
fn turned(v: Vec2, angle: f64) -> Vec2 {
    let (s, c) = (m::sin(angle), m::cos(angle));
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

impl Loop {
    fn centre(&self) -> Vec2 {
        self.p + self.d.perp() * (self.side * self.radius)
    }

    /// The point of the circle after a turn of `theta` from `p`, and the heading there.
    pub fn at(&self, theta: f64) -> (Vec2, Vec2) {
        let c = self.centre();
        let turn = self.side * theta;
        (c + turned(self.p - c, turn), turned(self.d, turn))
    }

    /// The circle's arcs from the turn `from` to the turn `to`, each of at most a quarter turn.
    pub fn arcs(&self, from: f64, to: f64) -> Vec<Segment> {
        let span = to - from;
        if !(span.is_finite() && span * self.radius > MIN_LEN) {
            return Vec::new();
        }
        let n = (span / ARC_TURN - 1e-9).ceil().clamp(1.0, 8.0) as usize;
        let bulge = self.side * m::tan(span / n as f64 / 4.0);
        (0..n)
            .map(|k| Segment {
                a: self.at(from + span * k as f64 / n as f64).0,
                b: self.at(from + span * (k + 1) as f64 / n as f64).0,
                bulge,
            })
            .collect()
    }

    /// The way from `from` (a point and its unit heading) to `to` that turns only the way the
    /// circle does, with the turning radius `q`: an arc, a line, an arc. `None` when the two
    /// are too near each other for it, or it would turn by more than `turn` (a full turn more
    /// than the part of the circle it stands for).
    fn through(
        &self,
        from: (Vec2, Vec2),
        to: (Vec2, Vec2),
        q: f64,
        turn: f64,
    ) -> Option<Vec<Segment>> {
        let a = from.0 + from.1.perp() * (self.side * q);
        let b = to.0 + to.1.perp() * (self.side * q);
        let len = (b - a).length();
        if !(len.is_finite() && len > MIN_LEN) {
            return None;
        }
        let u = (b - a) * (1.0 / len);
        // The turn from one heading to another, the circle's way round.
        let sweep =
            |h0: Vec2, h1: Vec2| (self.side * m::atan2(h0.cross(h1), h0.dot(h1))).rem_euclid(TAU);
        let (first, last) = (sweep(from.1, u), sweep(u, to.1));
        if first + last > turn + 1e-6 {
            return None;
        }
        let off = u.perp() * (self.side * q);
        let (ta, tb) = (a - off, b - off);
        let arc = |p0: Vec2, p1: Vec2, sweep: f64| Segment {
            a: p0,
            b: p1,
            bulge: self.side * m::tan(sweep / 4.0),
        };
        let mut out = Vec::with_capacity(3);
        // An arc of less than a full turn whose ends do not coincide.
        if first * q > MIN_LEN && first < TAU - 1e-6 {
            out.push(arc(from.0, ta, first));
        }
        out.push(Segment {
            a: out.last().map_or(from.0, |s| s.b),
            b: if last * q > MIN_LEN { tb } else { to.0 },
            bulge: 0.0,
        });
        if last * q > MIN_LEN && last < TAU - 1e-6 {
            out.push(arc(tb, to.0, last));
        }
        Some(out)
    }
}

/// A bow in place of a loop's circle: the circle's arcs before the way through, the way
/// through, and the circle's arcs after it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bow {
    pub before: Vec<Segment>,
    pub through: Vec<Segment>,
    pub after: Vec<Segment>,
}

/// The bow for the circle `lp` that leaves it at the turn `from` and joins it again at the
/// turn `to` (0 ≤ `from` < `to` ≤ 2π). `None` when the way through is not shorter than the
/// circle by a part worth a move, or the numbers are not ones a bow can be built from.
pub(super) fn bow(lp: &Loop, from: f64, to: f64) -> Option<Bow> {
    let r = lp.radius;
    if !(r.is_finite() && r >= MIN_RADIUS && from.is_finite() && to.is_finite())
        || !(lp.p.is_finite() && lp.d.is_finite())
        || !(from >= 0.0 && to <= TAU && to - from >= MIN_TURN)
    {
        return None;
    }
    let through = lp.through(lp.at(from), lp.at(to), TURN_SHARE * r, to - from)?;
    Some(Bow {
        before: lp.arcs(0.0, from),
        through,
        after: lp.arcs(to, TAU),
    })
}
