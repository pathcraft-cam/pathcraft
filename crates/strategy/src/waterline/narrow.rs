//! Free space the net cannot see: at a level, room for the tool between the net's nodes (a slot
//! a little wider than the tool, a bore the tool just fits), found, traced on a finer net of its
//! own or reported; and the space the tool does not fit at all, reported as narrower than the
//! tool.
//!
//! Source: the cutter-location surface as an inverse tool offset (B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998): a point q of the part
//! at height dz above a level keeps the cutter's axis out of the open disc around q whose radius
//! is the cutter's radius at the height dz above its tip. A square of the plane inside one such
//! disc holds no free point; neither does one inside the union of two, which is decided on
//! either side of their radical axis (H. S. M. Coxeter, "Introduction to Geometry", 2nd ed.,
//! Wiley 1969, §6.5: on a circle's side of the axis a point of the union lies in that circle),
//! each part being convex. Squares no disc pair covers are split in four with new drops at their
//! centre and edge midpoints, a region quadtree (H. Samet, "The Design and Analysis of Spatial
//! Data Structures", Addison-Wesley 1990, ch. 1), until a drop is free or the square is smaller
//! than the search resolves ([`STOP`]). The space out of the tool's reach is the complement of
//! the free cutter locations grown by a disc (J. Serra, "Image Analysis and Mathematical
//! Morphology", Academic Press 1982, ch. II, dilation), taken on the net's nodes.
//!
//! The search is for the *vertex* cutter (the parent module's note): where it fits, a loop has
//! room. Its blocked disc around a part point is the base cutter's grown by the vertex cutter's
//! growth `g`. The discs come from points of the part that the drops name (a drop's contact
//! point, the part's top above a node) and from the triangles within the cutter's radius of a
//! square: of each, the point nearest the square among those above the level.
//!
//! Which cells are searched: those whose corners are all blocked, that no single point of the
//! part blocks as a whole (decided once per cell for every level, `Sight`), where the level is
//! open at a corner (the part's top there is at or below it) and through or beside which no loop
//! of the net passes (free space beside a loop is the fringe of what the loop follows: a contour
//! may bulge into a cell without passing a node). In such a cell every free disc of the vertex
//! cutter's locations wider than `STOP` holds one of the search's drops, unless the level's
//! budget of drops ran out (which is reported); narrower room counts as none. Open space that
//! holds no node of the net is not searched: only a rounded cutter's tip enters it, by at most
//! spacing² / (8 · radius).
//!
//! The search and the finer nets check the command's cancellation token between cells; a check
//! only reads the token.

use super::net::Cutters;
use super::net::Net;
use super::net::PlaceError;
use crate::WALL_MARGIN;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::Contact;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use pathcraft_mesh::Mesh;
use std::collections::BTreeSet;

/// Squares of this size (mm) or less are not split again: free room narrower than this counts
/// as none. A square's nine drops lie half its size apart.
pub(crate) const STOP: f64 = 5.0 * WALL_MARGIN;
/// The diameter (mm) of the cutter that measures the part's top above a node.
pub(crate) const NEEDLE_D: f64 = 2e-6;
/// Drops of one level's search at most; where they run out, the level says so.
pub(crate) const MAX_SEARCH_DROPS: usize = 60_000;
/// Nodes of one finer net at most, and nodes dropped on for all finer nets of a level.
pub(crate) const MAX_PATCH_NODES: usize = 1_000_000;
pub(crate) const MAX_PATCH_DROPS: usize = 400_000;
/// Looking at this many nodes of a finer net costs as much of that as one drop.
const PATCH_SCAN: usize = 64;
/// A finer net's spacing as a fraction of the one before it, the net's own first.
pub(crate) const PATCH_FRACTION: f64 = 1.0 / 4.0;
/// A blocked disc is taken this much (mm) smaller, and a part point this much (mm) lower, than
/// computed: above the rounding of a drop (the bull-nose edge solve's 1e-7 mm) and the needle's
/// radius.
const R_SAFE: f64 = 2e-6;
const Z_SAFE: f64 = 1e-6;
/// The lowest part of a triangle looked at for a point that blocks a square starts this far
/// (mm) above the level.
const LOW: f64 = 2.0 * Z_SAFE;

/// The vertex cutter as the search sees it: the base cutter's radius and corner radius (0 flat,
/// the radius for a ball) and the vertex cutter's growth over it in the plane.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shape {
    pub r: f64,
    pub c: f64,
    pub g: f64,
}

impl Shape {
    /// The height of the base cutter's lower envelope above its tip at the distance `d` from
    /// its axis, `None` at or beyond its radius.
    fn prof(&self, d: f64) -> Option<f64> {
        let c = self.c.clamp(0.0, self.r);
        let flat = self.r - c;
        if d.is_nan() || d >= self.r {
            None
        } else if d <= flat {
            Some(0.0)
        } else {
            let t = d - flat;
            Some(c - ((c - t) * (c + t)).max(0.0).sqrt())
        }
    }

    /// The radius of the open disc around a part point `dz` above a level in which the vertex
    /// cutter's axis cannot be at that level (0: the point blocks nothing).
    fn rho(&self, dz: f64) -> f64 {
        let dz = dz - Z_SAFE;
        if dz.is_nan() || dz <= 0.0 {
            return 0.0;
        }
        let c = self.c.clamp(0.0, self.r);
        let base = if dz >= c {
            self.r
        } else {
            self.r - c + (dz * (2.0 * c - dz)).max(0.0).sqrt()
        };
        base + self.g - R_SAFE
    }

    /// The level below which the part point `q` blocks the vertex cutter at every one of
    /// `pts` (and so on their convex hull); `−∞` when it reaches them at no level.
    fn level(&self, q: Vec3, pts: &[Vec2]) -> f64 {
        let dmax = pts
            .iter()
            .map(|&p| (p - q.xy()).length())
            .fold(0.0, f64::max);
        let d = (dmax - self.g + R_SAFE).max(0.0);
        self.prof(d).map_or(f64::NEG_INFINITY, |h| q.z - Z_SAFE - h)
    }
}

/// The point of the triangle whose projection is nearest `p` in the plane, the highest of them
/// where several lie above each other (a vertical triangle).
fn top_point_near(t: &[Vec3; 3], p: Vec2) -> Vec3 {
    near_above(t, p, f64::NEG_INFINITY).unwrap_or(t[0])
}

/// The point of the triangle's part at or above the height `zc` whose projection is nearest
/// `p` in the plane (the highest of them where several lie above each other); `None` when the
/// triangle lies below `zc`.
fn near_above(t: &[Vec3; 3], p: Vec2, zc: f64) -> Option<Vec3> {
    let (a, b, c) = (t[0], t[1], t[2]);
    let area = (b.xy() - a.xy()).cross(c.xy() - a.xy());
    if area.abs() > 1e-12 {
        let wa = (b.xy() - p).cross(c.xy() - p) / area;
        let wb = (c.xy() - p).cross(a.xy() - p) / area;
        let wc = 1.0 - wa - wb;
        let z = wa * a.z + wb * b.z + wc * c.z;
        if wa >= 0.0 && wb >= 0.0 && wc >= 0.0 && z >= zc {
            return Some(Vec3::new(p.x, p.y, z));
        }
    }
    // The part at or above `zc`: a convex polygon of at most four corners.
    let mut poly: Vec<Vec3> = Vec::with_capacity(4);
    for (u, v) in [(a, b), (b, c), (c, a)] {
        if u.z >= zc {
            poly.push(u);
        }
        if (u.z >= zc) != (v.z >= zc) {
            let s = ((zc - u.z) / (v.z - u.z)).clamp(0.0, 1.0);
            let x = u + (v - u) * s;
            poly.push(Vec3::new(x.x, x.y, zc.max(u.z.min(v.z))));
        }
    }
    let n = poly.len();
    let mut best: Option<(Vec3, f64)> = None;
    for k in 0..n {
        let (Some(&u), Some(&v)) = (poly.get(k), poly.get((k + 1) % n)) else {
            continue;
        };
        let e = v.xy() - u.xy();
        let ee = e.dot(e);
        let q = if ee > 0.0 {
            let s = ((p - u.xy()).dot(e) / ee).clamp(0.0, 1.0);
            u + (v - u) * s
        } else if u.z >= v.z {
            u
        } else {
            v
        };
        let d = (q.xy() - p).length();
        best = match best {
            Some((bq, bd)) if !(d < bd - 1e-12 || (d <= bd + 1e-12 && q.z > bq.z)) => {
                Some((bq, bd))
            }
            Some((_, bd)) => Some((q, bd.min(d))),
            None => Some((q, d)),
        };
    }
    best.map(|b| b.0)
}

/// Whether the square with the corners `pts` lies in the union of the open discs `(centre,
/// radius)` `d1` and `d2`: its corners do, and so does every point where the discs' radical
/// axis leaves it.
fn two_cover(pts: &[Vec2; 4], d1: (Vec2, f64), d2: (Vec2, f64)) -> bool {
    let pow = |d: (Vec2, f64), p: Vec2| (p - d.0).dot(p - d.0) - d.1 * d.1;
    let f = |p: Vec2| pow(d1, p) - pow(d2, p);
    for k in 0..4 {
        let (Some(&p), Some(&q)) = (pts.get(k), pts.get((k + 1) % 4)) else {
            return false;
        };
        let (fp, fq) = (f(p), f(q));
        if pow(d1, p).min(pow(d2, p)) >= 0.0 {
            return false;
        }
        if (fp < 0.0) != (fq < 0.0) && fp != fq {
            let x = p + (q - p) * (fp / (fp - fq));
            if pow(d1, x).max(pow(d2, x)) >= 0.0 {
                return false;
            }
        }
    }
    true
}

/// What the net knows beyond its heights, computed once for every level: the part's top above
/// each node, and for each cell the level below which a single point of the part blocks all of
/// it.
pub(crate) struct Sight {
    tops: Vec<f64>,
    cert: Vec<f64>,
}

impl Sight {
    /// From the base cutter's `drops` on the nodes of `net` (row by row) and the needle's.
    pub fn new(
        net: &Net,
        drops: &[Option<Contact>],
        needle: &DropCutter,
        part: &Mesh,
        shape: &Shape,
    ) -> Result<Sight, DropError> {
        let (nx, ny) = (net.nx, net.ny);
        let rows: Vec<usize> = (0..=ny).collect();
        let top_row = |&j: &usize| -> Result<Vec<f64>, DropError> {
            let points: Vec<Vec3> = (0..=nx)
                .map(|i| {
                    let p = net.node(i, j);
                    Vec3::new(p.x, p.y, 0.0)
                })
                .collect();
            Ok(needle
                .drop_many(&points)?
                .iter()
                .map(|c| c.map_or(f64::NEG_INFINITY, |c| c.tip.z))
                .collect())
        };
        let mut tops: Vec<f64> = Vec::with_capacity((nx + 1) * (ny + 1));
        for (j, r) in rows
            .iter()
            .zip(crate::par::map_until(&rows, top_row, Result::is_err))
        {
            match r {
                Some(r) => tops.extend(r?),
                None => tops.extend(top_row(j)?),
            }
        }
        let at = |i: usize, j: usize| j * (nx + 1) + i;
        let cells: Vec<usize> = (0..ny).collect();
        let cert_row = |&j: &usize| -> Vec<f64> {
            (0..nx)
                .map(|i| {
                    let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                    let pts = corners.map(|(a, b)| net.node(a, b));
                    let centre = net.node(i, j) + Vec2::new(0.5 * net.h, 0.5 * net.h);
                    let mut best = f64::NEG_INFINITY;
                    for ((a, b), p) in corners.iter().zip(pts) {
                        if let Some(&t) = tops.get(at(*a, *b))
                            && t.is_finite()
                        {
                            best = best.max(shape.level(Vec3::new(p.x, p.y, t), &pts));
                        }
                        if let Some(Some(c)) = drops.get(at(*a, *b)) {
                            best = best.max(shape.level(c.point, &pts));
                            if let Some(t) = part.triangle(c.triangle) {
                                best = best.max(shape.level(top_point_near(&t, centre), &pts));
                            }
                        }
                    }
                    best
                })
                .collect()
        };
        let cert: Vec<f64> = crate::par::map(&cells, cert_row)
            .into_iter()
            .flatten()
            .collect();
        Ok(Sight { tops, cert })
    }

    /// The part's top above node `(i, j)` (`−∞` where there is none).
    fn top(&self, net: &Net, i: usize, j: usize) -> f64 {
        self.tops
            .get(j * (net.nx + 1) + i)
            .copied()
            .unwrap_or(f64::INFINITY)
    }

    /// Whether one point of the part blocks all of cell `(i, j)` at `limit`.
    fn certified(&self, net: &Net, i: usize, j: usize, limit: f64) -> bool {
        self.cert
            .get(j * net.nx + i)
            .is_some_and(|&level| limit < level)
    }
}

/// A drop of the vertex cutter during the search.
#[derive(Clone, Copy)]
struct Sample {
    p: Vec2,
    /// The points of the part it names: its contact, and the part's top there.
    contact: Option<Contact>,
    top: f64,
}

/// Room for the tool the net did not see: the net's cell and a location free for the vertex
/// cutter in it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Room {
    pub cell: (usize, usize),
    pub at: Vec2,
}

/// What the search of one level found.
#[derive(Default)]
pub(crate) struct Rooms {
    pub rooms: Vec<Room>,
    /// Where the budget of drops ran out (the cells after it were not searched).
    pub stopped: Option<Vec2>,
}

/// What became of a square.
enum Outcome {
    Free(Vec2),
    Dead,
    Stopped,
}

/// The search for room the net cannot see.
pub(crate) struct Finder<'a> {
    pub net: &'a Net,
    pub sight: Sight,
    pub needle: DropCutter<'a>,
    pub part: &'a Mesh,
    pub bvh: &'a Bvh,
    pub shape: Shape,
}

impl Finder<'_> {
    /// Whether every corner of cell `(i, j)` is blocked at `limit` and none lies on the net's
    /// border.
    pub fn dark(&self, i: usize, j: usize, limit: f64) -> bool {
        let net = self.net;
        i >= 1
            && j >= 1
            && i + 1 < net.nx
            && j + 1 < net.ny
            && [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                .iter()
                .all(|&(a, b)| net.value(a, b) > limit)
    }

    fn sample(&self, cut: &Cutters, p: Vec2, limit: f64) -> Result<Sample, DropError> {
        let at = Vec3::new(p.x, p.y, 0.0);
        let contact = cut.vertex.drop_at(at)?.filter(|c| c.tip.z > limit);
        let top = match contact {
            Some(_) => self
                .needle
                .drop_at(at)?
                .map_or(f64::NEG_INFINITY, |c| c.tip.z),
            None => f64::NEG_INFINITY,
        };
        Ok(Sample { p, contact, top })
    }

    /// The points of triangle `t` that may block a square around `centre` at `limit`: the
    /// nearest of its part just above the level, and of its parts high enough for a wider
    /// section of a rounded cutter.
    fn blockers(&self, t: &[Vec3; 3], centre: Vec2, limit: f64) -> [Option<Vec3>; 3] {
        let c = self.shape.c.clamp(0.0, self.shape.r);
        [LOW, 0.25 * c + LOW, c + LOW].map(|dz| near_above(t, centre, limit + dz))
    }

    /// Whether the square `pts` (centre `centre`) holds no free location of the vertex cutter
    /// at `limit`, because one point of the part blocks all of it (a point that `samples`
    /// name, or one of a triangle near it), or two of the named points do together.
    fn covered(&self, pts: &[Vec2; 4], centre: Vec2, samples: &[Sample], limit: f64) -> bool {
        let blocks = |q: Vec3| limit < self.shape.level(q, pts);
        let mut named: Vec<Vec3> = Vec::with_capacity(5 * samples.len());
        for s in samples {
            if s.top.is_finite() {
                named.push(Vec3::new(s.p.x, s.p.y, s.top));
            }
            if let Some(c) = s.contact {
                named.push(c.point);
                if let Some(t) = self.part.triangle(c.triangle) {
                    named.extend(self.blockers(&t, centre, limit).into_iter().flatten());
                }
            }
        }
        if named.iter().any(|&q| blocks(q)) {
            return true;
        }
        // Any triangle a point of which could reach the whole square.
        let reach = self.shape.r + self.shape.g;
        let mut found = false;
        self.bvh.for_each_in_xy(
            centre - Vec2::new(reach, reach),
            centre + Vec2::new(reach, reach),
            |_, t| {
                if !found && t.iter().any(|v| v.z > limit) {
                    found = self
                        .blockers(t, centre, limit)
                        .into_iter()
                        .flatten()
                        .any(blocks);
                }
            },
        );
        if found {
            return true;
        }
        let discs: Vec<(Vec2, f64)> = named
            .iter()
            .map(|q| (q.xy(), self.shape.rho(q.z - limit)))
            .filter(|d| d.1 > 0.0)
            .collect();
        discs
            .iter()
            .enumerate()
            .any(|(k, &d1)| discs.iter().skip(k + 1).any(|&d2| two_cover(pts, d1, d2)))
    }

    /// Searches the square from `o` with side `s` and the corner samples `corners`
    /// (counter-clockwise from `o`, all blocked).
    fn square(
        &self,
        cut: &Cutters,
        o: Vec2,
        s: f64,
        corners: [Sample; 4],
        limit: f64,
        budget: &mut usize,
    ) -> Result<Outcome, DropError> {
        let pts = corners.map(|c| c.p);
        let half = 0.5 * s;
        let centre = o + Vec2::new(half, half);
        if self.covered(&pts, centre, &corners, limit) {
            return Ok(Outcome::Dead);
        }
        if *budget < 5 {
            return Ok(Outcome::Stopped);
        }
        *budget -= 5;
        // The centre, then the middles of the bottom, right, top and left edges.
        let mut fresh: Vec<Sample> = Vec::with_capacity(5);
        for d in [
            Vec2::new(half, half),
            Vec2::new(half, 0.0),
            Vec2::new(s, half),
            Vec2::new(half, s),
            Vec2::new(0.0, half),
        ] {
            let m = self.sample(cut, o + d, limit)?;
            if m.contact.is_none() {
                return Ok(Outcome::Free(m.p));
            }
            fresh.push(m);
        }
        let (&[c, b, r, t, l], true) = (fresh.as_slice(), s > STOP) else {
            return Ok(Outcome::Dead);
        };
        let [c0, c1, c2, c3] = corners;
        let mut stopped = false;
        for (origin, quad) in [
            (o, [c0, b, c, l]),
            (o + Vec2::new(half, 0.0), [b, c1, r, c]),
            (o + Vec2::new(half, half), [c, r, c2, t]),
            (o + Vec2::new(0.0, half), [l, c, t, c3]),
        ] {
            match self.square(cut, origin, half, quad, limit, budget)? {
                Outcome::Free(p) => return Ok(Outcome::Free(p)),
                Outcome::Stopped => stopped = true,
                Outcome::Dead => {}
            }
        }
        Ok(if stopped {
            Outcome::Stopped
        } else {
            Outcome::Dead
        })
    }

    /// The room for the tool at `limit` in the cells the net sees as blocked, in the order of
    /// the cells. A cell is searched when the level is open at one of its corners, `wanted`
    /// accepts its centre, and neither it nor a cell next to it is in `looped` (the cells the
    /// net's own loops pass through: free space there is the fringe of what a loop follows).
    pub fn rooms(
        &self,
        cut: &Cutters,
        limit: f64,
        looped: &BTreeSet<(usize, usize)>,
        wanted: &dyn Fn(Vec2) -> bool,
        cancel: &Cancel,
    ) -> Result<Rooms, PlaceError> {
        let net = self.net;
        let mut out = Rooms::default();
        let mut budget = MAX_SEARCH_DROPS;
        for j in 1..net.ny.saturating_sub(1) {
            cancel.check().map_err(|_| PlaceError::Cancelled)?;
            for i in 1..net.nx.saturating_sub(1) {
                if !self.dark(i, j, limit) || self.sight.certified(net, i, j, limit) {
                    continue;
                }
                let o = net.node(i, j);
                let centre = o + Vec2::new(0.5 * net.h, 0.5 * net.h);
                let open = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                    .iter()
                    .any(|&(a, b)| self.sight.top(net, a, b) <= limit);
                let by_loop =
                    (i - 1..=i + 1).any(|a| (j - 1..=j + 1).any(|b| looped.contains(&(a, b))));
                if !open || by_loop || !wanted(centre) {
                    continue;
                }
                let pts =
                    [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(a, b)| net.node(a, b));
                if self.covered(&pts, centre, &[], limit) {
                    continue;
                }
                if budget < 4 {
                    out.stopped.get_or_insert(centre);
                    return Ok(out);
                }
                budget -= 4;
                let mut corners = Vec::with_capacity(4);
                for (a, b) in [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)] {
                    let p = net.node(a, b);
                    // Blocked for the base cutter, so for the vertex cutter.
                    let contact = cut.vertex.drop_at(Vec3::new(p.x, p.y, 0.0))?;
                    corners.push(Sample {
                        p,
                        contact,
                        top: self.sight.top(net, a, b),
                    });
                }
                let &[c0, c1, c2, c3] = corners.as_slice() else {
                    continue;
                };
                cancel.check().map_err(|_| PlaceError::Cancelled)?;
                match self.square(cut, o, net.h, [c0, c1, c2, c3], limit, &mut budget)? {
                    Outcome::Free(at) => out.rooms.push(Room { cell: (i, j), at }),
                    Outcome::Stopped => {
                        out.stopped.get_or_insert(centre);
                        return Ok(out);
                    }
                    Outcome::Dead => {}
                }
            }
        }
        Ok(out)
    }

    /// The pieces of the level's space no tool position reaches: connected sets of nodes that
    /// are open at the level (the part's top there is at or below `limit`), `wanted`, and
    /// farther than `reach` from every node free for the base cutter and every cell of `rooms`.
    /// Each piece as its node farthest from the free ones and its area (mm²), in the order of
    /// their first nodes.
    pub fn unreached(
        &self,
        limit: f64,
        rooms: &[Room],
        reach: f64,
        wanted: &dyn Fn(Vec2) -> bool,
        cancel: &Cancel,
    ) -> Result<Vec<(Vec2, f64)>, PlaceError> {
        let net = self.net;
        let (w, hgt) = (net.nx + 1, net.ny + 1);
        let at = |i: usize, j: usize| j * w + i;
        let seeds: BTreeSet<(usize, usize)> = rooms
            .iter()
            .flat_map(|r| {
                let (i, j) = r.cell;
                [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
            })
            .collect();
        let free = |i: usize, j: usize| net.value(i, j) <= limit || seeds.contains(&(i, j));
        // Open, blocked nodes; without any, nothing is out of reach.
        let open = |i: usize, j: usize| {
            !free(i, j) && self.sight.top(net, i, j) <= limit && wanted(net.node(i, j))
        };
        let mut any = false;
        'rows: for j in 0..hgt {
            for i in 0..w {
                if open(i, j) {
                    any = true;
                    break 'rows;
                }
            }
        }
        if !any {
            return Ok(Vec::new());
        }
        // Each node's distance, in nodes, to the nearest free node of its row.
        const FAR: u32 = u32::MAX / 4;
        let mut dx: Vec<u32> = vec![FAR; w * hgt];
        for j in 0..hgt {
            cancel.check().map_err(|_| PlaceError::Cancelled)?;
            let mut run = FAR;
            for i in 0..w {
                run = if free(i, j) {
                    0
                } else {
                    run.saturating_add(1).min(FAR)
                };
                if let Some(d) = dx.get_mut(at(i, j)) {
                    *d = run;
                }
            }
            let mut run = FAR;
            for i in (0..w).rev() {
                run = if free(i, j) {
                    0
                } else {
                    run.saturating_add(1).min(FAR)
                };
                if let Some(d) = dx.get_mut(at(i, j)) {
                    *d = (*d).min(run);
                }
            }
        }
        let k = (reach / net.h).max(0.0);
        let rows = k.ceil().min(hgt as f64) as usize;
        let k2 = k * k;
        // The squared distance (in nodes) from node (i, j) to the nearest free node, if that is
        // beyond the reach.
        let beyond = |i: usize, j: usize| -> Option<f64> {
            let mut best = f64::INFINITY;
            for r in j.saturating_sub(rows)..=(j + rows).min(hgt - 1) {
                let dy = r.abs_diff(j) as f64;
                let d = dx.get(at(i, r)).copied().unwrap_or(FAR);
                if d < FAR {
                    best = best.min(d as f64 * d as f64 + dy * dy);
                    if best <= k2 {
                        return None;
                    }
                }
            }
            Some(best)
        };
        // (As `f32`, negative for the nodes within reach: a net may have millions of nodes.)
        let mut far: Vec<f32> = vec![-1.0; w * hgt];
        let mut firsts = Vec::new();
        for j in 0..hgt {
            cancel.check().map_err(|_| PlaceError::Cancelled)?;
            for i in 0..w {
                if open(i, j)
                    && let Some(d) = beyond(i, j)
                    && let Some(f) = far.get_mut(at(i, j))
                {
                    *f = d.min(f64::from(f32::MAX)) as f32;
                    firsts.push((i, j));
                }
            }
        }
        // Connected pieces (over shared edges of the net).
        let mut seen = vec![false; w * hgt];
        let mut out = Vec::new();
        for (i, j) in firsts {
            if seen.get(at(i, j)).copied().unwrap_or(true) {
                continue;
            }
            let mut stack = vec![(i, j)];
            let (mut count, mut deepest, mut depth) = (0usize, (i, j), f64::NEG_INFINITY);
            while let Some((a, b)) = stack.pop() {
                let Some(d) = far
                    .get(at(a, b))
                    .map(|&d| f64::from(d))
                    .filter(|&d| d >= 0.0)
                else {
                    continue;
                };
                match seen.get_mut(at(a, b)) {
                    Some(s) if !*s => *s = true,
                    _ => continue,
                }
                count += 1;
                if d > depth {
                    (depth, deepest) = (d, (a, b));
                }
                if a > 0 {
                    stack.push((a - 1, b));
                }
                if b > 0 {
                    stack.push((a, b - 1));
                }
                if a + 1 < w {
                    stack.push((a + 1, b));
                }
                if b + 1 < hgt {
                    stack.push((a, b + 1));
                }
            }
            out.push((net.node(deepest.0, deepest.1), count as f64 * net.h * net.h));
        }
        Ok(out)
    }
}

/// The rooms in groups whose cells touch (also across a gap of one cell, where a node of the
/// net happens to lie in the room), each in the order found.
pub(crate) fn groups(rooms: &[Room]) -> Vec<Vec<Room>> {
    let mut left: Vec<Room> = rooms.to_vec();
    let mut out = Vec::new();
    while let Some(first) = left.first().copied() {
        left.remove(0);
        let mut group = vec![first];
        let mut k = 0;
        while let Some(&g) = group.get(k) {
            let near =
                |r: &Room| r.cell.0.abs_diff(g.cell.0) <= 2 && r.cell.1.abs_diff(g.cell.1) <= 2;
            let (take, keep): (Vec<Room>, Vec<Room>) = left.iter().partition(|r| near(r));
            group.extend(take);
            left = keep;
            k += 1;
        }
        out.push(group);
    }
    out
}

/// A finer net over a group of rooms: the net, the cells of the coarse net its loops are kept
/// in, and those it has heights in (outside them it counts as blocked).
pub(crate) struct Patch {
    pub net: Net,
    pub keep: BTreeSet<(usize, usize)>,
    pub mask: BTreeSet<(usize, usize)>,
}

/// The finer net with the spacing `hf` for `group` on the coarse net `net`: over the group's
/// cells and two cells around them, heights by `base` on the nodes in those cells only (the
/// rest counts as blocked, like a net's border). `None` when it would have more than
/// [`MAX_PATCH_NODES`] nodes or need more drops than `drops` has left (which its drops and a
/// share of its nodes are taken from).
pub(crate) fn patch(
    net: &Net,
    base: &DropCutter,
    group: &[Room],
    hf: f64,
    drops: &mut usize,
) -> Result<Option<Patch>, DropError> {
    let cells: BTreeSet<(usize, usize)> = group.iter().map(|r| r.cell).collect();
    let grown = |by: usize| -> BTreeSet<(usize, usize)> {
        cells
            .iter()
            .flat_map(|&(i, j)| {
                (i.saturating_sub(by)..=i + by)
                    .flat_map(move |a| (j.saturating_sub(by)..=j + by).map(move |b| (a, b)))
            })
            .collect()
    };
    let (mask, keep) = (grown(2), grown(1));
    let (Some(i0), Some(i1), Some(j0), Some(j1)) = (
        mask.iter().map(|c| c.0).min(),
        mask.iter().map(|c| c.0).max(),
        mask.iter().map(|c| c.1).min(),
        mask.iter().map(|c| c.1).max(),
    ) else {
        return Ok(None);
    };
    if !(hf.is_finite() && hf > 0.0) {
        return Ok(None);
    }
    let origin = net.node(i0, j0);
    let nx = ((i1 + 1 - i0) as f64 * net.h / hf).ceil();
    let ny = ((j1 + 1 - j0) as f64 * net.h / hf).ceil();
    let nodes = (nx + 1.0) * (ny + 1.0);
    if !(nodes.is_finite() && nodes <= MAX_PATCH_NODES as f64) {
        return Ok(None);
    }
    let (nx, ny) = (nx as usize, ny as usize);
    // Looking at its nodes counts against the drops too, so many large nets with few nodes to
    // drop on stay bounded.
    let Some(left) = drops.checked_sub((nodes as usize) / PATCH_SCAN) else {
        return Ok(None);
    };
    *drops = left;
    let masked = |p: Vec2| net.cell_of(p).is_some_and(|c| mask.contains(&c));
    let fine = Net::masked(base, origin, hf, nx, ny, &masked, drops)?;
    Ok(fine.map(|net| Patch { net, keep, mask }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::UnitVec3;
    use pathcraft_tool::Cutter;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.next()
        }
    }

    /// The base shapes of the tests with their vertex cutters (grown by 0.002 mm).
    fn shapes() -> [(Shape, Cutter); 3] {
        let g = 0.002;
        [
            (Shape { r: 3.0, c: 0.0, g }, Cutter::Flat { d: 6.004 }),
            (
                Shape { r: 3.0, c: 3.0, g },
                Cutter::Bull { d: 6.004, r: 3.0 },
            ),
            (
                Shape { r: 3.0, c: 1.0, g },
                Cutter::Bull { d: 6.004, r: 1.0 },
            ),
        ]
    }

    /// A thin post `[-w, w]² × [0, top]`.
    fn post(w: f64, top: f64) -> Mesh {
        let v: Vec<Vec3> = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { -w } else { w },
                    if i & 2 == 0 { -w } else { w },
                    if i & 4 == 0 { 0.0 } else { top },
                )
            })
            .collect();
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let t = quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect();
        Mesh::new(v, t).unwrap()
    }

    #[test]
    fn a_point_of_the_part_blocks_the_vertex_cutter_where_its_disc_says() {
        // The top of a thin post is a point of the part: wherever the disc of a level says the
        // vertex cutter is blocked, its drop is above that level; and the disc is no smaller
        // than the cutter's section by more than the safety and the post's width.
        let part = post(1e-4, 5.0);
        let bvh = Bvh::new(&part).unwrap();
        let q = Vec3::new(0.0, 0.0, 5.0);
        let mut rng = Rng(0x5eed_0001);
        for (shape, vertex) in shapes() {
            let dc = DropCutter::new(&bvh, &vertex, UnitVec3::Z).unwrap();
            let (mut blocked, mut tight) = (0, 0);
            for _ in 0..400 {
                let p = Vec2::new(rng.range(-3.2, 3.2), rng.range(-3.2, 3.2));
                let limit = rng.range(1.0, 5.2);
                let h = dc
                    .drop_at(Vec3::new(p.x, p.y, 0.0))
                    .unwrap()
                    .map_or(f64::NEG_INFINITY, |c| c.tip.z);
                let d = p.length();
                if d < shape.rho(q.z - limit) {
                    blocked += 1;
                    assert!(h > limit, "{shape:?} {p} at {limit}: {h}");
                }
                // The same from the level a point blocks a set below.
                if limit < shape.level(q, &[p]) {
                    assert!(h > limit, "{shape:?} {p} below {limit}: {h}");
                } else if h > limit + 1e-3 && d > 1e-3 {
                    // Blocked well above the level although the point does not say so: only
                    // by the post's width.
                    tight += 1;
                    assert!(d + 3e-4 >= shape.rho(q.z - limit), "{shape:?} {p} {limit}");
                }
            }
            assert!(blocked > 50, "{shape:?}: {blocked} {tight}");
        }
        // No disc at or below the level, the full radius well above it.
        let (ball, _) = shapes()[1];
        assert_eq!(ball.rho(0.0), 0.0);
        assert_eq!(ball.rho(-1.0), 0.0);
        assert!((ball.rho(3.5) - 3.002).abs() < 1e-5);
        assert!(ball.level(q, &[Vec2::new(3.01, 0.0)]) == f64::NEG_INFINITY);
    }

    #[test]
    fn two_discs_cover_a_square_only_when_every_point_of_it_lies_in_one() {
        let mut rng = Rng(0x5eed_0002);
        let (mut yes, mut no) = (0, 0);
        for _ in 0..3000 {
            let d1 = (
                Vec2::new(rng.range(-2.0, 0.0), rng.range(-1.0, 1.0)),
                rng.range(0.5, 2.5),
            );
            let d2 = (
                Vec2::new(rng.range(0.0, 2.0), rng.range(-1.0, 1.0)),
                rng.range(0.5, 2.5),
            );
            let o = Vec2::new(rng.range(-2.0, 1.5), rng.range(-1.5, 1.0));
            let s = rng.range(0.05, 1.0);
            let pts = [
                o,
                o + Vec2::new(s, 0.0),
                o + Vec2::new(s, s),
                o + Vec2::new(0.0, s),
            ];
            let inside = |p: Vec2| (p - d1.0).length() < d1.1 || (p - d2.0).length() < d2.1;
            let all = (0..=20).all(|i| {
                (0..=20).all(|j| inside(o + Vec2::new(s * i as f64 / 20.0, s * j as f64 / 20.0)))
            });
            if two_cover(&pts, d1, d2) {
                yes += 1;
                assert!(all, "{pts:?} {d1:?} {d2:?}");
            } else if all {
                // Not claimed although the samples lie inside: the square touches the rim.
                no += 1;
            }
        }
        assert!(yes > 100, "{yes}");
        assert!(no < yes / 5, "{no} of {yes} covered squares not found");
        // A square across the lens of two discs that neither holds alone.
        let pts = [
            Vec2::new(-0.2, -0.2),
            Vec2::new(0.2, -0.2),
            Vec2::new(0.2, 0.2),
            Vec2::new(-0.2, 0.2),
        ];
        let (d1, d2) = ((Vec2::new(-2.9, 0.0), 3.0), (Vec2::new(2.9, 0.0), 3.0));
        assert!(two_cover(&pts, d1, d2));
        assert!(!two_cover(&pts, d1, (Vec2::new(3.1, 0.0), 3.0)));
    }

    #[test]
    fn the_point_of_a_triangle_nearest_in_the_plane_is_its_top_there() {
        // A vertical triangle: above the nearest point of its base line, its highest point.
        let wall = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 8.0),
        ];
        assert_eq!(
            top_point_near(&wall, Vec2::new(2.0, 1.0)),
            Vec3::new(2.0, 0.0, 4.0)
        );
        assert_eq!(
            top_point_near(&wall, Vec2::new(9.0, -1.0)),
            Vec3::new(4.0, 0.0, 8.0)
        );
        // A sloped one: the point above, or the nearest on its rim.
        let slope = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(4.0, 0.0, 1.0),
            Vec3::new(0.0, 4.0, 5.0),
        ];
        let q = top_point_near(&slope, Vec2::new(1.0, 1.0));
        assert!((q - Vec3::new(1.0, 1.0, 2.0)).length() < 1e-12, "{q:?}");
        let q = top_point_near(&slope, Vec2::new(2.0, -3.0));
        assert!((q - Vec3::new(2.0, 0.0, 1.0)).length() < 1e-12, "{q:?}");
        // One without area.
        let dot = [Vec3::new(1.0, 1.0, 1.0); 3];
        assert_eq!(top_point_near(&dot, Vec2::ZERO), dot[0]);
    }

    #[test]
    fn rooms_whose_cells_touch_are_one_group() {
        let room = |i: usize, j: usize| Room {
            cell: (i, j),
            at: Vec2::ZERO,
        };
        let rooms = [
            room(5, 5),
            room(20, 5),
            room(7, 6),
            room(9, 8),
            room(22, 7),
            room(40, 40),
        ];
        let cells: Vec<Vec<(usize, usize)>> = groups(&rooms)
            .iter()
            .map(|g| g.iter().map(|r| r.cell).collect())
            .collect();
        assert_eq!(
            cells,
            vec![
                vec![(5, 5), (7, 6), (9, 8)],
                vec![(20, 5), (22, 7)],
                vec![(40, 40)]
            ]
        );
    }
}
