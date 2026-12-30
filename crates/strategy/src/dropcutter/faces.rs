//! A raster limited to picked faces (M2m.5): it keeps a cutter location only where its
//! cutter's contact with the part lies on a picked face (`crate::contact`), and says where a
//! picked face no pass reaches lies, and why.
//!
//! Source: the contact is the drop-cutter's (B. K. Choi, R. B. Jerard, "Sculptured Surface
//! Machining: Theory and Applications", Kluwer 1998, as in `pathcraft_mesh::dropcutter`); the
//! rule for edges and corners is `crate::contact`'s.
//!
//! **Why the contact.** The cutter shapes the part only where it touches it. A location whose
//! cutter touches a picked face cuts that face, and one whose cutter touches another face cuts
//! that one; a location whose cutter touches nothing cuts air or, beside the part, the stock
//! down to the bottom. So the contact keeps every cut on the picked faces and none elsewhere;
//! the moves between two kept samples follow the surface as everywhere in a raster, and a pass
//! leaves the faces between samples by at most the sample spacing.
//!
//! **Faces no pass reaches.** A picked face no kept sample's contact lies on is a warning at its
//! entry of the selection, with the face's centre and why: it faces down; it is vertical (a
//! raster touches a wall only on its edges, which it shares with the faces beside it); it lies
//! below the bottom; it lies outside the boundary; the slope range leaves it out; it lies partly
//! below the bottom, which holds every pass touching it above it (a held sample counts no face
//! as reached); or no cutter location touches it, as on a face narrower than the passes or the cutter reaches. None
//! reached is nothing to cut.

use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::contact::ContactMask;
use crate::contact::faces_down;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Slope;
use pathcraft_mesh::Mesh;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The picked faces of a part: the mask by contact, and each face's triangles for the
/// diagnostics.
pub struct Picked {
    pub mask: ContactMask,
    /// Every picked triangle, by face.
    by_face: BTreeMap<u32, Vec<[Vec3; 3]>>,
    /// The selection's entries, in order (an entry's position locates its diagnostics).
    entries: Vec<u32>,
}

impl Picked {
    /// The faces `entries` of `part`, whose triangles' faces `of` gives (`Context::faces`).
    /// `at` is the selection's pointer. Without `of`, with `of` not one per triangle, or with a
    /// picked face that has no triangle, an error: the raster never cuts the whole part in their
    /// place.
    pub fn new(
        part: &Mesh,
        of: Option<&Arc<[Option<u32>]>>,
        entries: &[u32],
        at: &str,
    ) -> Result<Picked, StrategyError> {
        let Some(of) = of else {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                at,
                "the triangles of the picked faces did not reach the raster (its caller read no \
                 faces); it does not cut the whole part instead"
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
        let label: Vec<Option<u32>> = of
            .iter()
            .map(|f| f.filter(|f| wanted.contains(f)))
            .collect();
        let mut by_face: BTreeMap<u32, Vec<[Vec3; 3]>> = BTreeMap::new();
        for (k, f) in label.iter().enumerate() {
            if let (Some(f), Some(t)) = (f, part.triangle(k)) {
                by_face.entry(*f).or_default().push(t);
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
        Ok(Picked {
            mask: ContactMask::new(part, &label),
            by_face,
            entries: entries.to_vec(),
        })
    }
}

/// What the raster could reach, for [`unreached`]: its bottom, the box of its boundary in the
/// plane (where the tool centre goes), the grown cutter's radius, its slope range and the
/// selection's pointer.
pub struct Reach<'a> {
    pub bottom: f64,
    pub boundary: (Vec2, Vec2),
    pub radius: f64,
    pub slope: Option<&'a Slope>,
    pub at: &'a str,
}

/// The warnings for the picked faces no kept sample's contact lies on (none in `reached`), each
/// at its entry of the selection with the face's centre and why; at most
/// `waterline::MAX_REPORTED`, then one that counts the rest. `Ok(true)` when no face was
/// reached at all.
pub fn unreached(
    picked: &Picked,
    reached: &BTreeSet<u32>,
    reach: &Reach<'_>,
    out: &mut Vec<Diagnostic>,
) -> bool {
    let max = crate::waterline::MAX_REPORTED;
    let mut said = 0usize;
    let mut unsaid = 0usize;
    for (i, &f) in picked.entries.iter().enumerate() {
        if reached.contains(&f) {
            continue;
        }
        if said == max {
            unsaid += 1;
            continue;
        }
        said += 1;
        let tris = picked.by_face.get(&f).map_or(&[][..], Vec::as_slice);
        let (lo, hi) = bounds(tris);
        let centre = (lo + hi) * 0.5;
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{}/{i}", reach.at),
            message: format!(
                "picked face {f} is touched by no pass near ({}, {}, {}): {}",
                super::num(centre.x),
                super::num(centre.y),
                super::num(centre.z),
                why_unreached(tris, reach, lo, hi)
            ),
            at: None,
        });
    }
    if unsaid > 0 {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: reach.at.to_owned(),
            message: format!("{unsaid} more picked faces are touched by no pass"),
            at: None,
        });
    }
    picked.entries.iter().all(|f| !reached.contains(f))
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

/// Whether triangle `t` is vertical or turned down: its normal not above the plane by more than
/// the tolerance that reads a triangle as turned down (`crate::contact`).
fn vertical_or_down(t: &[Vec3; 3]) -> bool {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    len > 0.0 && n.z / len <= crate::contact::DOWN_COS
}

/// Whether the slope of triangle `t` against +Z lies in `slope`, as `crate::slope` reads it.
fn in_range(t: &[Vec3; 3], slope: &Slope) -> bool {
    let (lo, hi) = slope.range();
    let (cos_lo, cos_hi) = (m::sin_cos_deg(lo).1, m::sin_cos_deg(hi).1);
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    if len.is_nan() || len <= 0.0 {
        return false;
    }
    let cos = n.z / len;
    cos >= cos_hi - crate::slope::COS_TOL && cos <= cos_lo + crate::slope::COS_TOL
}

/// Why no pass reaches the face of `tris` (box `lo..hi`), as a user can act on it.
fn why_unreached(tris: &[[Vec3; 3]], reach: &Reach<'_>, lo: Vec3, hi: Vec3) -> String {
    let n = |x: f64| super::num(x);
    if tris.iter().all(faces_down) {
        return "it faces down (an underside), which a tool along +Z cannot reach from above"
            .to_owned();
    }
    if tris.iter().all(vertical_or_down) {
        return "it is vertical (a wall), which a raster touches only on its edges; a waterline \
                finishes it"
            .to_owned();
    }
    if hi.z < reach.bottom {
        return format!(
            "it lies below the raster's bottom ({} mm); lower the bottom to reach it",
            n(reach.bottom)
        );
    }
    let (bmin, bmax) = reach.boundary;
    let r = reach.radius;
    if lo.x > bmax.x + r || hi.x < bmin.x - r || lo.y > bmax.y + r || hi.y < bmin.y - r {
        return "it lies outside the boundary in the plane, where the raster cuts nothing; \
                widen the stock to reach it"
            .to_owned();
    }
    if let Some(s) = reach.slope
        && !tris.iter().any(|t| in_range(t, s))
    {
        let (a, b) = s.range();
        return format!(
            "its slope lies outside the operation's range from {}° to {}°; widen the range to \
             reach it",
            n(a),
            n(b)
        );
    }
    if lo.z < reach.bottom {
        return format!(
            "it lies partly below the raster's bottom ({} mm), which holds the passes above it \
             where they would touch it; lower the bottom to reach it",
            n(reach.bottom)
        );
    }
    "no cutter location touches it: the cutter touches the part beside it first (a face \
     narrower than the tool, a wall the cutter's side meets) or it lies between two passes; a \
     smaller stepover or a smaller tool reaches it"
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_a_face_gets_no_pass_is_its_own_text() {
        let v = Vec3::new;
        let slope = Slope {
            min_deg: Some(10.0),
            max_deg: Some(45.0),
        };
        let reach = Reach {
            bottom: 1.0,
            boundary: (Vec2::new(0.0, 0.0), Vec2::new(50.0, 50.0)),
            radius: 3.0,
            slope: Some(&slope),
            at: "/s",
        };
        let why = |t: [Vec3; 3]| {
            let (lo, hi) = bounds(&[t]);
            why_unreached(&[t], &reach, lo, hi)
        };
        let up = |x: f64, z: f64| [v(x, 0.0, z), v(x + 1.0, 0.0, z), v(x, 1.0, z)];
        // Rising 20° along x.
        let t = m::tan(m::deg_to_rad(20.0));
        let ramp = |x: f64| [v(x, 0.0, 5.0), v(x + 1.0, 0.0, 5.0 + t), v(x, 1.0, 5.0)];
        let reasons = [
            why([v(5.0, 5.0, 5.0), v(5.0, 6.0, 5.0), v(6.0, 5.0, 5.0)]),
            why([v(5.0, 5.0, 5.0), v(6.0, 5.0, 5.0), v(5.0, 5.0, 6.0)]),
            why(up(5.0, 0.5)),
            why(ramp(54.5)),
            why(up(5.0, 5.0)),
            // In range, from 0.8 to 1.16: partly below the bottom.
            why([v(5.0, 0.0, 0.8), v(6.0, 0.0, 0.8 + t), v(5.0, 1.0, 0.8)]),
            why(ramp(5.0)),
        ];
        for (k, part) in [
            "faces down",
            "vertical",
            "below the raster's bottom (1 mm)",
            "outside the boundary",
            "outside the operation's range from 10° to 45°",
            "partly below the raster's bottom (1 mm)",
            "no cutter location touches it",
        ]
        .iter()
        .enumerate()
        {
            assert!(reasons[k].contains(part), "{k}: {}", reasons[k]);
        }
        // Just inside the boundary's reach: not outside.
        assert!(!why(ramp(52.5)).contains("outside the boundary"));
        let distinct: BTreeSet<&String> = reasons.iter().collect();
        assert_eq!(distinct.len(), reasons.len());
    }
}
