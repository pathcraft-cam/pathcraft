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
use std::cell::RefCell;
use std::collections::BTreeMap;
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
    /// Every selected triangle (turned down or not), by face.
    by_face: BTreeMap<u32, Vec<[Vec3; 3]>>,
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
        if entries.is_empty() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "the selection names no face; select `all` for the whole part".to_owned(),
            ));
        }
        let wanted: BTreeSet<u32> = entries.iter().copied().collect();
        let mut touchable = Vec::new();
        let mut by_face: BTreeMap<u32, Vec<[Vec3; 3]>> = BTreeMap::new();
        for (k, f) in of.iter().enumerate() {
            let (Some(f), Some(pts)) = (f, part.triangle(k)) else {
                continue;
            };
            if !wanted.contains(f) {
                continue;
            }
            by_face.entry(*f).or_default().push(pts);
            if !faces_down(&pts) {
                touchable.push((pts, *f));
            }
        }
        if let Some((i, f)) = entries
            .iter()
            .enumerate()
            .find(|(_, f)| !by_face.contains_key(f))
        {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}/{i}"),
                format!("face {f} has no triangle in the part's mesh, so nothing can cut it"),
            ));
        }
        Ok(Selected {
            touchable,
            by_face,
            entries: entries.to_vec(),
        })
    }

    /// The lowest point of the selected faces (M2m.9: a faces waterline's default bottom).
    pub fn lowest(&self) -> f64 {
        self.by_face
            .values()
            .flatten()
            .flat_map(|t| t.iter().map(|p| p.z))
            .fold(f64::INFINITY, f64::min)
    }

    /// The selected triangles not turned down: the surface the loops finish.
    pub fn touchable(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.touchable.iter().map(|t| t.0)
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
    fn triangles_of(&self, f: u32) -> &[[Vec3; 3]] {
        self.by_face.get(&f).map_or(&[], Vec::as_slice)
    }
}

/// Whether triangle `t` is turned down (its normal by more than [`DOWN_COS`] below the plane).
pub(super) fn faces_down(t: &[Vec3; 3]) -> bool {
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
            let (Some(n1), Some(n2)) = (n.checked_add(1), n.checked_add(2)) else {
                return Err(err("the selected faces have too many vertices".to_owned()));
            };
            verts.extend_from_slice(&c);
            idx.push([n, n1, n2]);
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
            Some(bvh) => Some(crate::dropcutter::drop_along_z(
                bvh,
                &shape(r + d, corner + d),
                axis,
            )?),
            None => None,
        };
        Ok(Touch {
            drop,
            face: &below.face,
            d,
        })
    }

    /// Whether the vertex cutter at `p`, its tip at `limit`, comes within the band of a
    /// selected face (module note): `None` when of none, else the face its grown copy lands on
    /// (`None` inside should the contact name no triangle of the mesh, which it cannot; the
    /// vertex then counts as on the faces and no face as reached, so that face is still
    /// tested by [`unreached`]).
    pub fn face_at(&self, p: Vec2, limit: f64) -> Result<Option<Option<u32>>, DropError> {
        let Some(drop) = &self.drop else {
            return Ok(None);
        };
        let c = drop.drop_at(Vec3::new(p.x, p.y, 0.0))?;
        Ok(c.filter(|c| c.tip.z + self.d >= limit)
            .map(|c| self.face.get(c.triangle).copied()))
    }
}

/// One level's face test as the loops use it (`waterline::plan`): whether a point is on the
/// selected faces, and which faces the kept loops reach. Only a kept loop's vertex counts its
/// face; a slack move's place and the search for narrow space test without counting, so a
/// face no kept vertex reaches keeps its warning. The first drop error is kept for the level.
pub struct Tally<'a> {
    touch: Option<&'a Touch<'a>>,
    limit: f64,
    touched: RefCell<BTreeSet<u32>>,
    failed: RefCell<Option<DropError>>,
}

impl<'a> Tally<'a> {
    /// The tally of `touch` (`None`: no face selection, every point is on the faces) at the
    /// level's `limit`.
    pub fn new(touch: Option<&'a Touch<'a>>, limit: f64) -> Tally<'a> {
        Tally {
            touch,
            limit,
            touched: RefCell::new(BTreeSet::new()),
            failed: RefCell::new(None),
        }
    }

    /// Whether `p` is on the selected faces; with `count`, its face counts as reached. A drop
    /// error counts the point as on the faces (and is kept, failing the level).
    pub fn on_faces(&self, p: Vec2, count: bool) -> bool {
        let Some(t) = self.touch else {
            return true;
        };
        match t.face_at(p, self.limit) {
            Ok(Some(f)) => {
                if let (true, Some(f)) = (count, f) {
                    self.touched.borrow_mut().insert(f);
                }
                true
            }
            Ok(None) => false,
            Err(e) => {
                self.failed.borrow_mut().get_or_insert(e);
                true
            }
        }
    }

    /// The faces reached, and the first drop error.
    pub fn finish(self) -> (BTreeSet<u32>, Option<DropError>) {
        (self.touched.into_inner(), self.failed.into_inner())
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
/// entry of the selection (`Reach::at`) with the face's centre and why; at most
/// `MAX_REPORTED`, then one that counts the rest, so nothing goes unsaid. A face missing from
/// `touched` is tested again against the kept vertices near it ([`Kept`]), since a vertex near
/// two faces names only the one its grown cutter lands on. `checkpoint` runs before each face.
/// `Ok(true)` when no face got a loop at all.
pub fn unreached(
    selected: &Selected,
    touched: &BTreeSet<u32>,
    reach: &Reach<'_>,
    checkpoint: &dyn Fn() -> Result<(), StrategyError>,
    out: &mut Vec<Diagnostic>,
) -> Result<bool, StrategyError> {
    let kept = Kept::new(reach.kept, reach.r + reach.d);
    let mut reached = touched.clone();
    let mut said = 0usize;
    let mut unsaid = 0usize;
    for (i, &f) in selected.entries.iter().enumerate() {
        checkpoint()?;
        if reached.contains(&f) {
            continue;
        }
        let tris = selected.triangles_of(f);
        let (lo, hi) = bounds(tris);
        if again(tris, &kept, reach, lo, hi)? {
            reached.insert(f);
            continue;
        }
        if said == super::MAX_REPORTED {
            unsaid += 1;
            continue;
        }
        said += 1;
        let centre = (lo + hi) * 0.5;
        let why = why_unreached(tris, reach, lo, hi);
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
            at: None,
        });
    }
    if unsaid > 0 {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: reach.at.to_owned(),
            message: format!("{unsaid} more selected faces get no loop"),
            at: None,
        });
    }
    Ok(selected.entries.iter().all(|f| !reached.contains(f)))
}

/// The kept vertices in square buckets of a side `cell` (the vertex cutter's reach plus the
/// band), so that a face looks only at those near it.
struct Kept<'a> {
    cell: f64,
    buckets: BTreeMap<(i64, i64), Vec<&'a (Vec2, f64)>>,
}

impl<'a> Kept<'a> {
    fn new(kept: &'a [(Vec2, f64)], cell: f64) -> Kept<'a> {
        let mut buckets: BTreeMap<(i64, i64), Vec<&(Vec2, f64)>> = BTreeMap::new();
        if cell > 0.0 {
            for k in kept {
                buckets.entry(bucket(k.0, cell)).or_default().push(k);
            }
        }
        Kept { cell, buckets }
    }

    /// The kept vertices within `near` of the box `lo..hi` in the plane.
    fn near(&self, lo: Vec2, hi: Vec2, near: f64) -> Vec<(Vec2, f64)> {
        if self.buckets.is_empty() {
            return Vec::new();
        }
        let a = bucket(lo - Vec2::new(near, near), self.cell);
        let b = bucket(hi + Vec2::new(near, near), self.cell);
        self.buckets
            .range(a..=(b.0, b.1))
            .filter(|(k, _)| k.1 >= a.1 && k.1 <= b.1)
            .flat_map(|(_, v)| v.iter())
            .filter(|(p, _)| rect_dist(*p, lo, hi) <= near)
            .map(|&&k| k)
            .collect()
    }
}

/// The bucket of `p` for a side `cell` (saturating far out).
fn bucket(p: Vec2, cell: f64) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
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

/// Whether a kept vertex near the face of `tris` (box `lo..hi`) comes within the band of it,
/// level by level.
fn again(
    tris: &[[Vec3; 3]],
    kept: &Kept<'_>,
    reach: &Reach<'_>,
    lo: Vec3,
    hi: Vec3,
) -> Result<bool, StrategyError> {
    let touchable: Vec<Tri> = tris
        .iter()
        .filter(|t| !faces_down(t))
        .map(|t| (*t, 0))
        .collect();
    if touchable.is_empty() {
        return Ok(false);
    }
    let mut close = kept.near(lo.xy(), hi.xy(), reach.r + reach.d);
    close.sort_by(|a, b| a.1.total_cmp(&b.1));
    let err = |e: DropError| StrategyError::new(e.code(), reach.at, e.to_string());
    for level in close.chunk_by(|a, b| a.1 == b.1) {
        let Some(&(_, limit)) = level.first() else {
            continue;
        };
        let surface = below(touchable.iter(), limit + reach.d, reach.at)?;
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
