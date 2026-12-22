//! The parts of the rotary corpus (M6.18), generated in code: a hex bar, a square bar with a
//! pocket and holes on each of its four long faces, a bar with stepped bosses above and below,
//! and the drawings their 2D operations read. Every mesh is closed, its triangles facing out,
//! with no T-junction.
//!
//! Source: a prism's faces and an end cap fanned from a corner; a face of a box with holes by
//! ear clipping (`pathcraft_geom::triangulate`); the boundary of a union of boxes on a grid,
//! each wall split at every height its neighbours put on its edges (as `corpus_tests::columns`).
//! An arc of a hole or a rounded corner is a polygon around the circle (its edges tangent to
//! it), so the part's hollows hold the cut circle: the part's material lies outside the
//! tool's, never inside it.

use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;

/// The hex bar (49): across flats `2 · HEX_APOTHEM`, along X from 0 to `HEX_LENGTH`, its axis
/// the X axis, a flat face on top (normal +Z) and one every 60° about X.
pub const HEX_APOTHEM: f64 = 3.0;
pub const HEX_LENGTH: f64 = 8.0;

/// The hex bar's mesh (module docs).
pub fn hex_bar() -> Mesh {
    // The corners at 0°, 60°, … in the YZ plane: the face between 60° and 120° is the top.
    let r = HEX_APOTHEM / m::sin(60f64.to_radians());
    let corner = |k: usize| {
        let t = (60.0 * k as f64).to_radians();
        (r * m::cos(t), r * m::sin(t))
    };
    let mut vs = Vec::new();
    for x in [0.0, HEX_LENGTH] {
        for k in 0..6 {
            let (y, z) = corner(k);
            vs.push(Vec3::new(x, y, z));
        }
    }
    let mut ts = Vec::new();
    for k in 0..6u32 {
        let (a, b) = (k, (k + 1) % 6);
        // Counter-clockwise seen from outside: the corners turn counter-clockwise about +X.
        ts.push([a, b + 6, a + 6]);
        ts.push([a, b, b + 6]);
    }
    for k in 1..5u32 {
        // The end at x = 0 faces -X, the other +X.
        ts.push([0, k + 1, k]);
        ts.push([6, 6 + k, 6 + k + 1]);
    }
    Mesh::new(vs, ts).unwrap()
}

/// The square bar (50): `2 · BAR_HALF` square, along X from 0 to `BAR_LENGTH`, its axis the X
/// axis. On each long face the same features, as its operation frame shows them (the face up,
/// x along the bar, y across): a pocket with rounded corners and two blind holes, all centred
/// across the face, so that they read the same whichever way the face is turned.
pub const BAR_HALF: f64 = 12.0;
pub const BAR_LENGTH: f64 = 48.0;
/// The pocket: from x `POCKET_X.0` to `.1`, across `±POCKET_HALF`, `POCKET_DEPTH` deep, its
/// corners rounded to `POCKET_R`.
pub const POCKET_X: (f64, f64) = (6.0, 22.0);
pub const POCKET_HALF: f64 = 5.0;
pub const POCKET_DEPTH: f64 = 3.0;
pub const POCKET_R: f64 = 4.0;
/// The holes: at these x on the face's middle line, `HOLE_R` in radius, `HOLE_DEPTH` deep.
pub const HOLES_X: [f64; 2] = [32.0, 42.0];
pub const HOLE_R: f64 = 3.0;
pub const HOLE_DEPTH: f64 = 6.0;

/// Sides of a hole's polygon, and of a rounded corner's quarter.
const HOLE_SIDES: usize = 96;
const CORNER_SIDES: usize = 24;

/// The corners of a polygon around the arc about `c` of radius `r` from angle `a0` to `a1`
/// (degrees, counter-clockwise) in `n` sides tangent to it: its ends on the arc, the corners
/// between them at `r / cos(half a side's angle)`.
fn arc_around(c: Vec2, r: f64, a0: f64, a1: f64, n: usize) -> Vec<Vec2> {
    let step = (a1 - a0) / n as f64;
    let out_r = r / m::cos((step / 2.0).to_radians());
    let at = |rr: f64, deg: f64| {
        let t = deg.to_radians();
        Vec2::new(c.x + rr * m::cos(t), c.y + rr * m::sin(t))
    };
    let mut pts = vec![at(r, a0)];
    for k in 0..n {
        pts.push(at(out_r, a0 + step * (k as f64 + 0.5)));
    }
    pts.push(at(r, a1));
    pts
}

/// The pocket's outline in its face's frame, counter-clockwise.
pub fn pocket_outline() -> Vec<Vec2> {
    let (x0, x1) = POCKET_X;
    let (y0, y1) = (-POCKET_HALF, POCKET_HALF);
    let r = POCKET_R;
    let mut pts = Vec::new();
    for (c, a0) in [
        (Vec2::new(x1 - r, y0 + r), -90.0),
        (Vec2::new(x1 - r, y1 - r), 0.0),
        (Vec2::new(x0 + r, y1 - r), 90.0),
        (Vec2::new(x0 + r, y0 + r), 180.0),
    ] {
        pts.extend(arc_around(c, r, a0, a0 + 90.0, CORNER_SIDES));
    }
    pts
}

/// A hole's outline in its face's frame, counter-clockwise: a polygon around the circle, its
/// first corner on +x.
pub fn hole_outline(x: f64) -> Vec<Vec2> {
    let r = HOLE_R / m::cos((180.0 / HOLE_SIDES as f64).to_radians());
    (0..HOLE_SIDES)
        .map(|k| {
            let t = (360.0 * k as f64 / HOLE_SIDES as f64).to_radians();
            Vec2::new(x + r * m::cos(t), r * m::sin(t))
        })
        .collect()
}

/// The pocket and the holes of one face: each outline with its depth.
fn features() -> Vec<(Vec<Vec2>, f64)> {
    let mut f = vec![(pocket_outline(), POCKET_DEPTH)];
    f.extend(HOLES_X.iter().map(|&x| (hole_outline(x), HOLE_DEPTH)));
    f
}

/// A mesh being built, its vertices shared by exact coordinates.
#[derive(Default)]
struct Builder {
    index: BTreeMap<[u64; 3], u32>,
    vs: Vec<Vec3>,
    ts: Vec<[u32; 3]>,
}

impl Builder {
    fn vertex(&mut self, p: Vec3) -> u32 {
        // -0 and 0 are one coordinate.
        let key = [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits());
        *self.index.entry(key).or_insert_with(|| {
            self.vs.push(p);
            (self.vs.len() - 1) as u32
        })
    }

    /// The triangle of `a, b, c`, turned to face along `n`.
    fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, n: Vec3) {
        let t = [self.vertex(a), self.vertex(b), self.vertex(c)];
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            return;
        }
        let normal = (b - a).cross(c - a);
        self.ts.push(if normal.dot(n) >= 0.0 {
            t
        } else {
            [t[0], t[2], t[1]]
        });
    }

    fn mesh(self) -> Mesh {
        Mesh::new(self.vs, self.ts).unwrap()
    }
}

/// The square bar's face `k` (0 to 3) turned into place: a point `(x, y, z)` of the face's own
/// frame (the face at `z = BAR_HALF`, its outward normal +Z) turned `90° · k` about +X. Turns by
/// quarter turns are exact: coordinates are only swapped and negated.
fn quarter_turn(k: usize, p: Vec3) -> Vec3 {
    match k % 4 {
        0 => p,
        1 => Vec3::new(p.x, -p.z, p.y),
        2 => Vec3::new(p.x, -p.y, -p.z),
        _ => Vec3::new(p.x, p.z, -p.y),
    }
}

/// The square bar's mesh (module docs).
pub fn featured_bar() -> Mesh {
    let mut b = Builder::default();
    let (h, l) = (BAR_HALF, BAR_LENGTH);
    let feats = features();
    for k in 0..4 {
        let at = |x: f64, y: f64, z: f64| quarter_turn(k, Vec3::new(x, y, z));
        let up = at(0.0, 0.0, 1.0);
        // The face: its rectangle (counter-clockwise from above) with the outlines as holes
        // (clockwise).
        let mut pts = vec![
            Vec2::new(0.0, -h),
            Vec2::new(l, -h),
            Vec2::new(l, h),
            Vec2::new(0.0, h),
        ];
        let outer: Vec<u32> = (0..4).collect();
        let mut holes = Vec::new();
        for (outline, _) in &feats {
            let start = pts.len() as u32;
            pts.extend(outline.iter().copied());
            holes.push((start..pts.len() as u32).rev().collect::<Vec<u32>>());
        }
        let tris = pathcraft_geom::triangulate(&pts, &outer, &holes).unwrap();
        for [i, j, q] in tris {
            let p = |i: u32| pts[i as usize];
            b.triangle(
                at(p(i).x, p(i).y, h),
                at(p(j).x, p(j).y, h),
                at(p(q).x, p(q).y, h),
                up,
            );
        }
        // Each feature's walls (facing into the hollow) and floor (facing up).
        for (outline, depth) in &feats {
            let floor = h - depth;
            let n = outline.len();
            for s in 0..n {
                let (p, q) = (outline[s], outline[(s + 1) % n]);
                // The outline runs counter-clockwise: the hollow lies to its left.
                let inward = Vec3::new(-(q.y - p.y), q.x - p.x, 0.0);
                let wall = quarter_turn(k, inward);
                let (a, bb, c, d) = (
                    at(p.x, p.y, h),
                    at(q.x, q.y, h),
                    at(q.x, q.y, floor),
                    at(p.x, p.y, floor),
                );
                b.triangle(a, bb, c, wall);
                b.triangle(a, c, d, wall);
            }
            let fan: Vec<u32> = (0..n as u32).collect();
            let tris = pathcraft_geom::triangulate(outline, &fan, &[]).unwrap();
            for [i, j, q] in tris {
                let p = |i: u32| outline[i as usize];
                b.triangle(
                    at(p(i).x, p(i).y, floor),
                    at(p(j).x, p(j).y, floor),
                    at(p(q).x, p(q).y, floor),
                    up,
                );
            }
        }
    }
    // The ends.
    for (x, n) in [(0.0, -1.0), (l, 1.0)] {
        let c = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(y, z)| Vec3::new(x, y, z));
        let out = Vec3::new(n, 0.0, 0.0);
        b.triangle(c[0], c[1], c[2], out);
        b.triangle(c[0], c[2], c[3], out);
    }
    b.mesh()
}

/// The drawing every face of the square bar reads in its operation frame (D65): the pocket's
/// outline as a polyline with its corners as arcs, and the holes as circles.
pub fn featured_bar_dxf() -> String {
    let (x0, x1) = POCKET_X;
    let pocket =
        crate::corpus_tests::rounded_rect(x0, -POCKET_HALF, x1 - x0, 2.0 * POCKET_HALF, POCKET_R);
    let circles: Vec<(f64, f64, f64)> = HOLES_X.iter().map(|&x| (x, 0.0, HOLE_R)).collect();
    crate::corpus_tests::dxf(4, &[pocket], &circles)
}

/// A closed solid of rectangular slabs (51): the grid `xs × ys` (increasing), the cell `(i, j)`
/// from `lo(i, j)` to `hi(i, j)` (`lo < hi`; neighbouring slabs overlap). The walls between
/// slabs carry every vertex their neighbours put on their edges, so no edge has a T-junction.
pub fn slabs(
    xs: &[f64],
    ys: &[f64],
    lo: impl Fn(usize, usize) -> f64,
    hi: impl Fn(usize, usize) -> f64,
) -> Mesh {
    let (nx, ny) = (xs.len() - 1, ys.len() - 1);
    let span = |i: isize, j: isize| -> Option<(f64, f64)> {
        if i < 0 || j < 0 || i as usize >= nx || j as usize >= ny {
            None
        } else {
            Some((lo(i as usize, j as usize), hi(i as usize, j as usize)))
        }
    };
    // The heights at which the walls meeting at grid point (a, b) put vertices.
    let corner = |a: usize, b: usize| {
        let (a, b) = (a as isize, b as isize);
        let mut zs: Vec<f64> = [(a - 1, b - 1), (a, b - 1), (a - 1, b), (a, b)]
            .into_iter()
            .filter_map(|(i, j)| span(i, j))
            .flat_map(|(l, h)| [l, h])
            .collect();
        zs.sort_by(f64::total_cmp);
        zs.dedup();
        zs
    };
    let mut bld = Builder::default();
    for j in 0..ny {
        for i in 0..nx {
            let (l, h) = (lo(i, j), hi(i, j));
            for (z, n) in [(h, 1.0), (l, -1.0)] {
                let q = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                    .map(|(a, b)| Vec3::new(xs[a], ys[b], z));
                let up = Vec3::new(0.0, 0.0, n);
                bld.triangle(q[0], q[1], q[2], up);
                bld.triangle(q[0], q[2], q[3], up);
            }
        }
    }
    // The wall along the grid edge from point `p` to point `q` over the heights `[z0, z1]`,
    // facing `n`: zipped between the two corners' vertices within it.
    let wall = |bld: &mut Builder, p: (usize, usize), q: (usize, usize), z0, z1, n| {
        let chain = |(a, b): (usize, usize)| -> Vec<Vec3> {
            corner(a, b)
                .into_iter()
                .filter(|&z| z >= z0 && z <= z1)
                .map(|z| Vec3::new(xs[a], ys[b], z))
                .collect()
        };
        let (ca, cb) = (chain(p), chain(q));
        let (mut i, mut k) = (0, 0);
        while i + 1 < ca.len() || k + 1 < cb.len() {
            let up_a = i + 1 < ca.len() && (k + 1 >= cb.len() || ca[i + 1].z <= cb[k + 1].z);
            if up_a {
                bld.triangle(ca[i], cb[k], ca[i + 1], n);
                i += 1;
            } else {
                bld.triangle(ca[i], cb[k], cb[k + 1], n);
                k += 1;
            }
        }
    };
    // The parts of `a` that `b` does not cover, each facing from `a` towards `b`.
    let exposed = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| -> Vec<(f64, f64)> {
        match (a, b) {
            (None, _) => vec![],
            (Some(a), None) => vec![a],
            (Some((al, ah)), Some((bl, bh))) => {
                let mut v = Vec::new();
                if al < bl {
                    v.push((al, bl.min(ah)));
                }
                if ah > bh {
                    v.push((bh.max(al), ah));
                }
                v
            }
        }
    };
    for a in 0..=nx {
        for j in 0..ny {
            let (l, r) = (
                span(a as isize - 1, j as isize),
                span(a as isize, j as isize),
            );
            for (z0, z1) in exposed(l, r) {
                wall(
                    &mut bld,
                    (a, j),
                    (a, j + 1),
                    z0,
                    z1,
                    Vec3::new(1.0, 0.0, 0.0),
                );
            }
            for (z0, z1) in exposed(r, l) {
                wall(
                    &mut bld,
                    (a, j),
                    (a, j + 1),
                    z0,
                    z1,
                    Vec3::new(-1.0, 0.0, 0.0),
                );
            }
        }
    }
    for b in 0..=ny {
        for i in 0..nx {
            let (d, u) = (
                span(i as isize, b as isize - 1),
                span(i as isize, b as isize),
            );
            for (z0, z1) in exposed(d, u) {
                wall(
                    &mut bld,
                    (i, b),
                    (i + 1, b),
                    z0,
                    z1,
                    Vec3::new(0.0, 1.0, 0.0),
                );
            }
            for (z0, z1) in exposed(u, d) {
                wall(
                    &mut bld,
                    (i, b),
                    (i + 1, b),
                    z0,
                    z1,
                    Vec3::new(0.0, -1.0, 0.0),
                );
            }
        }
    }
    bld.mesh()
}

/// The bar of stepped bosses (51): 40 mm along X, 20 mm across, its axis the X axis; a body
/// 12 mm thick (z ±6) with two bosses on top (to z 8 and 10) and a long one below (to z -8),
/// each machined from the side it stands on: A = 0 and A = 180. The bosses are 6 mm wide, so
/// the channels beside them (7 mm) take the 6 mm end mill; every level lies on a step of 2 mm
/// down from the stock's faces at ±10.
pub fn stepped_bar() -> Mesh {
    let xs = [0.0, 6.0, 16.0, 24.0, 34.0, 40.0];
    let ys = [-10.0, -3.0, 3.0, 10.0];
    slabs(
        &xs,
        &ys,
        |i, j| {
            if j == 1 && (1..=3).contains(&i) {
                -8.0
            } else {
                -6.0
            }
        },
        |i, j| match (i, j) {
            (1, 1) => 8.0,
            (3, 1) => 10.0,
            _ => 6.0,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every edge of a closed, consistently oriented mesh is used once in each direction.
    fn closed(m: &Mesh) -> bool {
        let mut edges = BTreeMap::new();
        for t in m.triangles() {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1))
    }

    /// The signed volume (positive when the triangles face out).
    fn volume(m: &Mesh) -> f64 {
        let v = m.vertices();
        m.triangles()
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| v[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    #[test]
    fn the_rotary_corpus_parts_are_closed_with_their_volumes() {
        let hex = hex_bar();
        assert!(closed(&hex));
        // A hexagon of apothem a has the area 2√3 · a².
        let want = 2.0 * 3f64.sqrt() * HEX_APOTHEM * HEX_APOTHEM * HEX_LENGTH;
        assert!((volume(&hex) - want).abs() < 1e-6, "{}", volume(&hex));

        let bar = featured_bar();
        assert!(closed(&bar));
        let full = (2.0 * BAR_HALF).powi(2) * BAR_LENGTH;
        let v = volume(&bar);
        assert!(v > 0.0 && v < full, "{v}");

        let stepped = stepped_bar();
        assert!(closed(&stepped));
        let want = 40.0 * 20.0 * 12.0 + 10.0 * 6.0 * 2.0 + 10.0 * 6.0 * 4.0 + 28.0 * 6.0 * 2.0;
        assert!(
            (volume(&stepped) - want).abs() < 1e-6,
            "{}",
            volume(&stepped)
        );
    }
}
