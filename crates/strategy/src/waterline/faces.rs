//! A waterline limited to selected faces (M2h.12): it cuts only where the cutter, at a level,
//! comes within a band of the faces a `faces` selection names, and says where a selected face
//! gets no loop.
//!
//! Source: the test is the drop-cutter's (inverse tool offset, B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998, as in
//! `pathcraft_mesh::dropcutter`) over the selected triangles alone, with the cutter grown by the
//! band: a cutter grown by a ball of radius `d` (the Minkowski sum) touches a triangle exactly
//! when the cutter itself comes within `d` of it, and the sum of a flat, ball or bull-nose end
//! mill and a ball is again one of them (Choi and Jerard's offset cutter). The selected
//! triangles are cut at a height by clipping each against a plane (I. E. Sutherland,
//! G. W. Hodgman, "Reentrant polygon clipping", Communications of the ACM 17(1), 1974).
//!
//! **The rule.** A loop vertex `p` at a level lies where the vertex cutter (module note of
//! `waterline`) with its tip at the level's limit just clears the part. It is *on the faces*
//! when that cutter comes within the band [`band`] of the selected surface below the limit plus
//! the band: the cutter grown by the band, its tip the band lower, dropped over the selected
//! triangles clipped at that height, stops at or above the limit less the band. The clip keeps
//! the tool's shank out of the test (a drop-cutter's tool runs up without end): beside a wall
//! the shank passes the edge of the top face above it, which this level does not cut. The test
//! is exact in 3D: a loop that runs above a selected floor without coming near it is not on
//! the floor, so selecting a pocket's floor does not keep the walls' loops at every level
//! above it, and selecting a top face does not keep the loops round its walls below it.
//!
//! **The band.** `d` = the step down, at least [`BAND_MIN`] and at most the tool radius. The
//! material a waterline leaves next to a face lies between two levels, within a step down of a
//! level's cutter; and the oracle counts a leftover cell as on a selected face unless an
//! unselected face is clearly nearer (`docs/oracle.md` §2, target faces). So every level whose
//! cutter comes within a step down of a selected face cuts there, and what is left uncut lies
//! nearer an unselected face. The cap: a coarse step down would otherwise stretch the pieces
//! far over unselected faces, and the material between two levels next to a face is bounded by
//! the cutter itself, never more than its radius away. The floor keeps a fine step down from
//! leaving a sliver at a face's edge.
//!
//! Triangles turned down (an overhang's underside, the part's base) are left out of the test, as
//! out of a slope range (`crate::slope`): a tool along +Z touches the part only on its upper
//! envelope, and a contact on an edge between such a triangle and one not turned down lies on
//! the latter too. A face of such triangles alone gets no loop, which is said.
//!
//! A loop that leaves the faces is cut into open pieces as at a slope range's edge
//! (`waterline::pieces`): each run of vertices on the faces with the vertex before and after it.

use super::rect_dist;
use super::shape;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropCutter;
use pathcraft_mesh::DropError;
use pathcraft_mesh::Mesh;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The band (mm) at least: a fine step down still covers a face's edge.
pub const BAND_MIN: f64 = 0.05;

/// A triangle whose normal points down by more than this (in the cosine against +Z) is turned
/// down.
const DOWN_COS: f64 = 1e-9;

/// The band of a waterline with step down `step` and a tool of radius `radius` (module note):
/// the step down, at least [`BAND_MIN`], at most the radius (which wins for a tool under
/// 0.1 mm across).
pub fn band(step: f64, radius: f64) -> f64 {
    step.max(BAND_MIN).min(radius)
}

/// A triangle as points, with its face.
type Tri = ([Vec3; 3], u32);

/// The selected faces of a part: their triangles not turned down (which the test reads), and
/// every selected triangle (for the diagnostics), each with its face.
pub struct Selected {
    touchable: Vec<Tri>,
    all: Vec<Tri>,
    /// The selection's entries, in order (an entry's position locates its diagnostics).
    entries: Vec<u32>,
}

impl Selected {
    /// The faces `entries` of `part`, whose triangles' faces `of` gives (`Context::faces`).
    /// `at` is the selection's pointer. Without `of`, with `of` not one per triangle, or with
    /// a selected face that has no triangle, an error: the waterline never cuts the whole part
    /// in their place.
    pub fn new(
        part: &Mesh,
        of: Option<&Arc<[Option<u32>]>>,
        entries: &[u32],
        at: &str,
    ) -> Result<Selected, StrategyError> {
        let Some(of) = of else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "the triangles of the selected faces did not reach the waterline (its caller \
                 read no faces); it does not cut the whole part instead"
                    .to_owned(),
            ));
        };
        if of.len() != part.triangle_count() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                format!(
                    "the faces name {} triangles, the part has {}",
                    of.len(),
                    part.triangle_count()
                ),
            ));
        }
        let wanted: BTreeSet<u32> = entries.iter().copied().collect();
        let (mut touchable, mut all) = (Vec::new(), Vec::new());
        for (k, f) in of.iter().enumerate() {
            let (Some(f), Some(pts)) = (f, part.triangle(k)) else {
                continue;
            };
            if !wanted.contains(f) {
                continue;
            }
            all.push((pts, *f));
            if !faces_down(&pts) {
                touchable.push((pts, *f));
            }
        }
        let have: BTreeSet<u32> = all.iter().map(|a| a.1).collect();
        if let Some((i, f)) = entries.iter().enumerate().find(|(_, f)| !have.contains(f)) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}/{i}"),
                format!("face {f} has no triangle in the part's mesh, so nothing can cut it"),
            ));
        }
        Ok(Selected {
            touchable,
            all,
            entries: entries.to_vec(),
        })
    }

    /// Whether no selected triangle can be touched (every one is turned down).
    pub fn untouchable(&self) -> bool {
        self.touchable.is_empty()
    }

    /// The selected surface at or below `top` (module note), for one level's test; `at` is the
    /// selection's pointer.
    pub fn below(&self, top: f64, at: &str) -> Result<Below, StrategyError> {
        below(self.touchable.iter(), top, at)
    }

    /// The triangles of face `f`, as points.
    fn triangles_of(&self, f: u32) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.all.iter().filter(move |a| a.1 == f).map(|a| a.0)
    }
}

/// Whether triangle `t` is turned down (its normal by more than [`DOWN_COS`] below the plane).
fn faces_down(t: &[Vec3; 3]) -> bool {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    len > 0.0 && n.z / len < -DOWN_COS
}

/// The part of triangle `t` at or below `top`: none, the triangle, or the one or two triangles
/// of the polygon the plane leaves (Sutherland–Hodgman against one plane).
fn clip_below(t: &[Vec3; 3], top: f64) -> Vec<[Vec3; 3]> {
    if t.iter().all(|p| p.z <= top) {
        return vec![*t];
    }
    let mut poly: Vec<Vec3> = Vec::with_capacity(4);
    for i in 0..3 {
        let (p, q) = (t[i], t[(i + 1) % 3]);
        let (pin, qin) = (p.z <= top, q.z <= top);
        if pin {
            poly.push(p);
        }
        if pin != qin {
            let s = (top - p.z) / (q.z - p.z);
            poly.push(p + (q - p) * s);
        }
    }
    (1..poly.len().saturating_sub(1))
        .filter_map(|k| Some([*poly.first()?, *poly.get(k)?, *poly.get(k + 1)?]))
        .collect()
}

/// The selected surface below a height: its triangles' hierarchy and each one's face; no
/// hierarchy when nothing selected lies that low.
pub struct Below {
    bvh: Option<Bvh>,
    face: Vec<u32>,
}

/// [`Selected::below`] of the triangles `tris`.
fn below<'a>(
    tris: impl Iterator<Item = &'a Tri>,
    top: f64,
    at: &str,
) -> Result<Below, StrategyError> {
    let err = |e: String| StrategyError::new(code::INVALID_VALUE, at, e);
    let (mut verts, mut idx, mut face) = (Vec::new(), Vec::new(), Vec::new());
    for (t, f) in tris {
        for c in clip_below(t, top) {
            let n = u32::try_from(verts.len()).map_err(|e| err(e.to_string()))?;
            verts.extend_from_slice(&c);
            idx.push([n, n + 1, n + 2]);
            face.push(*f);
        }
    }
    if idx.is_empty() {
        return Ok(Below {
            bvh: None,
            face: Vec::new(),
        });
    }
    let mesh = Mesh::new(verts, idx).map_err(|e| err(e.to_string()))?;
    let bvh = Bvh::new(&mesh).map_err(|e| StrategyError::new(e.code(), at, e.to_string()))?;
    Ok(Below {
        bvh: Some(bvh),
        face,
    })
}

/// The test of one level: the vertex cutter grown by the band, over the selected surface below
/// the level's limit plus the band.
pub struct Touch<'a> {
    /// `None`: nothing selected lies that low, and no vertex is on the faces.
    drop: Option<DropCutter<'a>>,
    face: &'a [u32],
    d: f64,
}

impl<'a> Touch<'a> {
    /// The test with band `d` for a vertex cutter of radius `r` and corner radius `corner`,
    /// along `axis`, over `below`.
    pub fn new(
        below: &'a Below,
        r: f64,
        corner: f64,
        d: f64,
        axis: UnitVec3,
    ) -> Result<Touch<'a>, DropError> {
        let drop = match &below.bvh {
            Some(bvh) => Some(DropCutter::new(bvh, &shape(r + d, corner + d), axis)?),
            None => None,
        };
        Ok(Touch {
            drop,
            face: &below.face,
            d,
        })
    }

    /// The face the vertex cutter at `p`, its tip at `limit`, comes within the band of (the
    /// one its grown copy lands on; module note), or `None` when it comes within the band of
    /// none.
    pub fn face_at(&self, p: Vec2, limit: f64) -> Result<Option<u32>, DropError> {
        let Some(drop) = &self.drop else {
            return Ok(None);
        };
        let c = drop.drop_at(Vec3::new(p.x, p.y, 0.0))?;
        Ok(c.filter(|c| c.tip.z + self.d >= limit).map(|c| {
            // The contact's triangle is one of the mesh's, so it has its face; `MAX` names no
            // face of a selection, should it not.
            self.face.get(c.triangle).copied().unwrap_or(u32::MAX)
        }))
    }
}

/// What the waterline reached, for [`unreached`]: its levels' heights, the band, the vertex
/// cutter, the stock in the plane and the tool radius.
pub struct Reach<'a> {
    pub top: f64,
    pub bottom: f64,
    pub d: f64,
    pub r: f64,
    pub corner: f64,
    pub axis: UnitVec3,
    pub stock: (Vec2, Vec2),
    pub radius: f64,
    /// Every kept vertex, with its level's limit.
    pub kept: &'a [(Vec2, f64)],
    /// The selection's pointer.
    pub at: &'a str,
}

/// The warnings for the selected faces no kept loop reaches (none in `touched`), each at its
/// entry of the selection (`Reach::at`) with the face's centre and why. A face missing from
/// `touched` is tested again against every kept vertex near it, since a vertex near two faces
/// names only the one its grown cutter lands on. `Ok(true)` when no face got a loop at all.
pub fn unreached(
    selected: &Selected,
    touched: &BTreeSet<u32>,
    reach: &Reach<'_>,
    out: &mut Vec<Diagnostic>,
) -> Result<bool, StrategyError> {
    let mut reached = touched.clone();
    for (i, &f) in selected.entries.iter().enumerate() {
        if reached.contains(&f) {
            continue;
        }
        let tris: Vec<[Vec3; 3]> = selected.triangles_of(f).collect();
        let (lo, hi) = bounds(&tris);
        if again(selected, f, reach, lo, hi)? {
            reached.insert(f);
            continue;
        }
        let centre = (lo + hi) * 0.5;
        let why = why_unreached(&tris, reach, lo, hi);
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{}/{i}", reach.at),
            message: format!(
                "selected face {f} gets no loop near ({}, {}, {}): {why}",
                super::num(centre.x),
                super::num(centre.y),
                super::num(centre.z)
            ),
        });
    }
    Ok(selected.entries.iter().all(|f| !reached.contains(f)))
}

/// The box of `tris`.
fn bounds(tris: &[[Vec3; 3]]) -> (Vec3, Vec3) {
    let inf = f64::INFINITY;
    let mut lo = Vec3::new(inf, inf, inf);
    let mut hi = Vec3::new(-inf, -inf, -inf);
    for p in tris.iter().flatten() {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    (lo, hi)
}

/// Whether a kept vertex near face `f` (box `lo..hi`) comes within the band of it, level by
/// level.
fn again(
    selected: &Selected,
    f: u32,
    reach: &Reach<'_>,
    lo: Vec3,
    hi: Vec3,
) -> Result<bool, StrategyError> {
    let near = reach.r + reach.d;
    let mut close: Vec<(Vec2, f64)> = reach
        .kept
        .iter()
        .filter(|(p, _)| rect_dist(*p, lo.xy(), hi.xy()) <= near)
        .copied()
        .collect();
    close.sort_by(|a, b| a.1.total_cmp(&b.1));
    let err = |e: DropError| StrategyError::new(e.code(), reach.at, e.to_string());
    let tris: Vec<&Tri> = selected.touchable.iter().filter(|t| t.1 == f).collect();
    if tris.is_empty() {
        return Ok(false);
    }
    for level in close.chunk_by(|a, b| a.1 == b.1) {
        let Some(&(_, limit)) = level.first() else {
            continue;
        };
        let surface = below(tris.iter().copied(), limit + reach.d, reach.at)?;
        let touch =
            Touch::new(&surface, reach.r, reach.corner, reach.d, reach.axis).map_err(err)?;
        for &(p, limit) in level {
            if touch.face_at(p, limit).map_err(err)?.is_some() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Why no loop reaches the face of `tris` (box `lo..hi`), as a user can act on it.
fn why_unreached(tris: &[[Vec3; 3]], reach: &Reach<'_>, lo: Vec3, hi: Vec3) -> String {
    let n = |x: f64| super::num(x);
    if lo.z > reach.top + reach.d {
        return format!(
            "it lies above the waterline's top ({} mm); raise the top to reach it",
            n(reach.top)
        );
    }
    if hi.z < reach.bottom - reach.d {
        return format!(
            "it lies below the waterline's bottom ({} mm); lower the bottom to reach it",
            n(reach.bottom)
        );
    }
    if tris.iter().all(faces_down) {
        return "it faces down (an underside), which a tool along +Z cannot reach from above"
            .to_owned();
    }
    let (smin, smax) = reach.stock;
    let overlaps = lo.x < smax.x && hi.x > smin.x && lo.y < smax.y && hi.y > smin.y;
    let far = [
        Vec2::new(lo.x, lo.y),
        Vec2::new(hi.x, hi.y),
        Vec2::new(lo.x, hi.y),
        Vec2::new(hi.x, lo.y),
    ]
    .iter()
    .all(|&p| rect_dist(p, smin, smax) >= reach.radius);
    if far && !overlaps {
        return "it lies outside the stock in the plane, where the waterline cuts nothing; \
                widen the stock to reach it"
            .to_owned();
    }
    format!(
        "no level's cutter comes within {} mm of it: it lies between two levels or is \
         narrower than the tool reaches; a smaller step down, flat levels or a smaller tool \
         reaches it",
        n(reach.d)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_a_face_gets_no_loop_is_its_own_text() {
        let v = Vec3::new;
        let reach = Reach {
            top: 10.0,
            bottom: 0.0,
            d: 1.0,
            r: 2.0,
            corner: 0.0,
            axis: UnitVec3::Z,
            stock: (Vec2::new(0.0, 0.0), Vec2::new(50.0, 50.0)),
            radius: 2.0,
            kept: &[],
            at: "/s",
        };
        let why = |t: [Vec3; 3]| {
            let (lo, hi) = bounds(&[t]);
            why_unreached(&[t], &reach, lo, hi)
        };
        let up = |x: f64, z: f64| [v(x, 0.0, z), v(x + 1.0, 0.0, z), v(x, 1.0, z)];
        let reasons = [
            why(up(5.0, 12.0)),
            why(up(5.0, -2.0)),
            why([v(5.0, 5.0, 5.0), v(5.0, 6.0, 5.0), v(6.0, 5.0, 5.0)]),
            why(up(80.0, 5.0)),
            why(up(5.0, 5.0)),
        ];
        assert!(
            reasons[0].contains("above the waterline's top (10 mm)"),
            "{}",
            reasons[0]
        );
        assert!(
            reasons[1].contains("below the waterline's bottom (0 mm)"),
            "{}",
            reasons[1]
        );
        assert!(reasons[2].contains("faces down"), "{}", reasons[2]);
        assert!(reasons[3].contains("outside the stock"), "{}", reasons[3]);
        assert!(
            reasons[4].contains("no level's cutter comes within 1 mm"),
            "{}",
            reasons[4]
        );
        let distinct: BTreeSet<&String> = reasons.iter().collect();
        assert_eq!(distinct.len(), reasons.len());
    }

    #[test]
    fn a_triangle_is_clipped_to_what_lies_below_the_plane() {
        let v = Vec3::new;
        let t = [v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(0.0, 0.0, 2.0)];
        assert_eq!(clip_below(&t, 5.0), vec![t]);
        assert!(clip_below(&t, -1.0).is_empty());
        // Cut at 1: a quadrilateral, as two triangles, every point at or below 1.
        let c = clip_below(&t, 1.0);
        assert_eq!(c.len(), 2);
        assert!(c.iter().flatten().all(|p| p.z <= 1.0));
        // One corner below: one triangle.
        let one = clip_below(&[v(0.0, 0.0, 0.0), v(2.0, 0.0, 2.0), v(0.0, 2.0, 2.0)], 1.0);
        assert_eq!(one.len(), 1);
    }
}
