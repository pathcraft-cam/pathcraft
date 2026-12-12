//! A waterline limited to selected faces (M2h.12): it cuts only where the cutter, at a level,
//! comes within a band of the faces a `faces` selection names, and says where a selected face
//! gets no loop.
//!
//! Source: the test is the drop-cutter's (inverse tool offset, B. K. Choi, R. B. Jerard,
//! "Sculptured Surface Machining: Theory and Applications", Kluwer 1998, as in
//! `pathcraft_mesh::dropcutter`) over the selected triangles alone, with the cutter grown by the
//! band: a cutter grown by a ball of radius `d` (the Minkowski sum) touches a triangle exactly
//! when the cutter itself comes within `d` of it, and the sum of a flat, ball or bull-nose end
//! mill and a ball is again one of them (Choi and Jerard's offset cutter).
//!
//! **The rule.** A loop vertex `p` at a level lies where the vertex cutter (module note of
//! `waterline`) with its tip at the level's limit just clears the part. It is *on the faces*
//! when that cutter comes within the band [`band`] of a selected triangle: the cutter grown by
//! the band, its tip the band lower, dropped over the selected triangles alone, stops at or
//! above the limit less the band. The test is exact in 3D: a loop that runs above a selected
//! floor without coming near it is not on the floor, so selecting a pocket's floor does not
//! keep the walls' loops at every level above it.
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

/// A face whose triangles' normals all point down by more than this (in the cosine against +Z)
/// faces down: an underside.
const DOWN_COS: f64 = 1e-9;

/// The band of a waterline with step down `step` and a tool of radius `radius` (module note):
/// the step down, at least [`BAND_MIN`], at most the radius (which wins for a tool under
/// 0.1 mm across).
pub fn band(step: f64, radius: f64) -> f64 {
    step.max(BAND_MIN).min(radius)
}

/// The selected faces of a part: the mesh of their triangles alone and, for each, its face.
pub struct Selected {
    mesh: Mesh,
    /// The face of each triangle of `mesh`.
    face: Vec<u32>,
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
        let mut tris = Vec::new();
        let mut face = Vec::new();
        for (t, f) in part.triangles().iter().zip(of.iter()) {
            if let Some(f) = f
                && wanted.contains(f)
            {
                tris.push(*t);
                face.push(*f);
            }
        }
        let have: BTreeSet<u32> = face.iter().copied().collect();
        if let Some((i, f)) = entries.iter().enumerate().find(|(_, f)| !have.contains(f)) {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}/{i}"),
                format!("face {f} has no triangle in the part's mesh, so nothing can cut it"),
            ));
        }
        let mesh = Mesh::new(part.vertices().to_vec(), tris)
            .map_err(|e| StrategyError::new(code::INVALID_VALUE, at, e.to_string()))?;
        Ok(Selected {
            mesh,
            face,
            entries: entries.to_vec(),
        })
    }

    /// The hierarchy the test drops over; `at` is the selection's pointer.
    pub fn bvh(&self, at: &str) -> Result<Bvh, StrategyError> {
        Bvh::new(&self.mesh).map_err(|e| StrategyError::new(e.code(), at, e.to_string()))
    }

    /// The triangles of face `f`, as points.
    fn triangles_of(&self, f: u32) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.face
            .iter()
            .enumerate()
            .filter(move |(_, g)| **g == f)
            .filter_map(|(t, _)| self.mesh.triangle(t))
    }
}

/// The test of one waterline: the vertex cutter grown by the band, over the selected faces.
pub struct Touch<'a> {
    drop: DropCutter<'a>,
    selected: &'a Selected,
    d: f64,
}

impl<'a> Touch<'a> {
    /// The test with band `d` for a vertex cutter of radius `r` and corner radius `corner`,
    /// along `axis`, over `bvh` (of `selected`).
    pub fn new(
        selected: &'a Selected,
        bvh: &'a Bvh,
        r: f64,
        corner: f64,
        d: f64,
        axis: UnitVec3,
    ) -> Result<Touch<'a>, DropError> {
        let drop = DropCutter::new(bvh, &shape(r + d, corner + d), axis)?;
        Ok(Touch { drop, selected, d })
    }

    /// The face the vertex cutter at `p`, its tip at `limit`, comes within the band of (the
    /// one its grown copy lands on; module note), or `None` when it comes within the band of
    /// none.
    pub fn face_at(&self, p: Vec2, limit: f64) -> Result<Option<u32>, DropError> {
        let c = self.drop.drop_at(Vec3::new(p.x, p.y, 0.0))?;
        Ok(c.filter(|c| c.tip.z + self.d >= limit).map(|c| {
            // The contact's triangle is one of the mesh's, so it has its face; `MAX` names no
            // face of a selection, should it not.
            self.selected
                .face
                .get(c.triangle)
                .copied()
                .unwrap_or(u32::MAX)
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
/// entry of the selection (`Reach::at`) with the face's centre and why. A face missing from `touched`
/// is tested again against every kept vertex near it, since a vertex near two faces names only
/// the one its grown cutter lands on. `Ok(true)` when no face got a loop at all.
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
        if again(&tris, reach, lo, hi)? {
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

/// Whether a kept vertex near the face of `tris` (box `lo..hi`) comes within the band of it.
fn again(tris: &[[Vec3; 3]], reach: &Reach<'_>, lo: Vec3, hi: Vec3) -> Result<bool, StrategyError> {
    let near = reach.r + reach.d;
    let close: Vec<&(Vec2, f64)> = reach
        .kept
        .iter()
        .filter(|(p, _)| rect_dist(*p, lo.xy(), hi.xy()) <= near)
        .collect();
    if close.is_empty() {
        return Ok(false);
    }
    let err = |e: String| StrategyError::new(code::INVALID_VALUE, reach.at, e);
    let mut verts = Vec::with_capacity(3 * tris.len());
    let mut idx = Vec::with_capacity(tris.len());
    for t in tris {
        let n = u32::try_from(verts.len()).map_err(|e| err(e.to_string()))?;
        verts.extend_from_slice(t);
        idx.push([n, n + 1, n + 2]);
    }
    let mesh = Mesh::new(verts, idx).map_err(|e| err(e.to_string()))?;
    let bvh = Bvh::new(&mesh).map_err(|e| err(e.to_string()))?;
    let one = Selected {
        face: vec![0; mesh.triangle_count()],
        mesh,
        entries: vec![0],
    };
    let touch = Touch::new(&one, &bvh, reach.r, reach.corner, reach.d, reach.axis)
        .map_err(|e| err(e.to_string()))?;
    for &&(p, limit) in &close {
        if touch
            .face_at(p, limit)
            .map_err(|e| err(e.to_string()))?
            .is_some()
        {
            return Ok(true);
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
    let down = tris.iter().all(|t| {
        let nz = (t[1] - t[0]).cross(t[2] - t[0]);
        let len = nz.length();
        len > 0.0 && nz.z / len < -DOWN_COS
    });
    if down {
        return "it faces down (an underside), which a tool along +Z cannot reach from above"
            .to_owned();
    }
    let (smin, smax) = reach.stock;
    let far = [
        Vec2::new(lo.x, lo.y),
        Vec2::new(hi.x, hi.y),
        Vec2::new(lo.x, hi.y),
        Vec2::new(hi.x, lo.y),
    ]
    .iter()
    .all(|&p| rect_dist(p, smin, smax) >= reach.radius)
        && !(lo.x < smax.x && hi.x > smin.x && lo.y < smax.y && hi.y > smin.y);
    if far {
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
