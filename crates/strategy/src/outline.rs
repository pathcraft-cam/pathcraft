//! Part outlines for nesting (M5.18): the area a part covers seen along the setup's tool axis,
//! as regions with holes, grown by half the separation that nesting keeps between parts.
//!
//! Source: a solid's projection and the Minkowski sum of a set with a disc. A drawing's outline
//! is its even-odd regions (`geom::regions_from_loops`, as the `regions` selection reads them,
//! [`crate::planar`]). A mesh's outline is its silhouette, the union of the projections of its
//! triangles, built as the faces of the planar arrangement of the projected triangles that no
//! triangle covers (M. de Berg, O. Cheong, M. van Kreveld, M. Overmars, "Computational
//! Geometry: Algorithms and Applications", 3rd ed., Springer 2008, §2.3, boolean operations as
//! labelled faces of an overlay; `zlevel::material`, which does the same for the part above a
//! level). For a closed mesh whose triangles all face one way (every edge used once in each
//! direction), the triangles facing +Z already cover the silhouette: a vertical line through
//! the solid crosses its surface as often upwards as downwards, so it meets at least one
//! triangle of each facing; only those are projected. Two of them that share an edge project to
//! opposite sides of it, so the outline's boundary lies on the projected contour of that set
//! (its edges whose other triangle faces down), and only the contour is arranged: the faces it
//! bounds are labelled covered or not by a point inside each (`zlevel::material`). The work then
//! grows with the contour, not with the triangles. Any other mesh arranges every projected
//! triangle. Triangles without area seen along the axis (vertical walls, degenerate
//! triangles) are left out; on a closed mesh their projections are edges of the others'.
//!
//! **Growing** by g (half the separation) is the dilation by a disc of radius g (J. Serra,
//! "Image Analysis and Mathematical Morphology", Academic Press 1982, ch. II), done as the
//! erosion of the complement: in a rectangle R around the part, the complement C = R − S of the
//! outline S is shrunk by g face by face (`Region::offset`, PathCraft's own after Liu, Yong,
//! Zheng and Sun 2007) and S ⊕ g = R' − (C ⊖ g) in a rectangle R' that holds S ⊕ g and lies
//! inside R ⊖ g (`geom::difference`). Shrinking the complement merges parts of the outline that
//! come closer than 2g and closes holes narrower than 2g, which growing each region apart would
//! not. Arcs stay arcs. The mesh's complement moves `zlevel::material`'s pinch distance (1e-4
//! mm) into itself where its boundaries touch, which only grows the outline.
//!
//! **Decisions.**
//! - *Holes are kept*: a through-hole of a mesh or a drawing's hole is a hole of the outline.
//!   Pockets and blind holes are not: seen along the axis the part covers them.
//! - *Islands*: a part of several disjoint pieces (a drawing of several regions, a mesh of
//!   several bodies, a piece standing in another piece's hole) is one outline of several
//!   regions. The part is one rigid body whose pieces keep their places, so nesting moves them
//!   together; the regions come largest first.
//! - *Open curves* of a drawing bound no region; each must lie inside the outline (a curve its
//!   operations machine outside the outline would be cut where another part may lie), checked
//!   at points at most [`SAMPLE`] apart, else it is `unsupported`, naming the curve.
//! - *A part in another part's hole* is `unsupported`: the packer (jagua-rs 1.0) places no part
//!   inside another's holes, and placements stored by hand are held to the same rule
//!   ([`check_holes`]).
//! - *The tool axis* is the projection direction. This build projects along +Z only; any other
//!   axis is `unsupported_axis_mode` (golden rule 7). The outline lies in the workpiece frame's
//!   plane normal to the axis and records it.
//!
//! Every input-sized step is capped ([`Limits`]); the command's cancellation token is checked
//! between the steps and inside the arrangement (`geom::arrange_cancellable`).

use crate::StrategyError;
use crate::checkpoint;
use crate::code;
use crate::planar::loops_failure;
use crate::zlevel::material;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::difference;
use pathcraft_geom::m;
use pathcraft_geom::regions_from_loops;
use pathcraft_mesh::Mesh;

/// The largest growth (mm): half a separation of 20 m is no CNC sheet's.
pub const MAX_GROW: f64 = 10_000.0;
/// The largest distance (mm) between the points at which an open curve is checked.
pub const SAMPLE: f64 = 0.1;
/// Triangles whose projection has less area (mm²) are left out, and outline regions with less
/// are dropped.
const MIN_AREA: f64 = 1e-9;
/// A part reaching into another part's hole by less area (mm²) than this only touches it.
const MIN_OVERLAP: f64 = 1e-6;
/// An open curve's point this close (mm) to the outline's boundary lies on it.
const ON_BOUNDARY: f64 = 1e-6;
/// Arcs of the outline become chords within this (mm) where open curves are measured against
/// it; well below [`ON_BOUNDARY`].
const CHORD_TOL: f64 = 1e-7;
/// The margin (mm) of the rectangle around the part, beyond twice the growth.
const FRAME: f64 = 1.0;
/// Points of open curves, and parts, handled between two checks of the cancellation token.
const PER_CHECK: usize = 1024;

/// Caps on input-sized work (AGENTS.md rule 3); exceeding one is `too_large`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Triangles of a mesh part.
    pub max_triangles: usize,
    /// Segments of the arrangement of a mesh's projected triangles (its intersections are
    /// capped at 8 times this, `geom::arrange`).
    pub max_segments: usize,
    /// Offsetting and boolean work.
    pub offset: OffsetLimits,
    /// Points at which a drawing's open curves are checked, and points of an arc made into
    /// chords.
    pub max_samples: usize,
    /// Parts given to [`check_holes`].
    pub max_parts: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_triangles: 2_000_000,
            // As Z-level roughing's arrangements.
            max_segments: 4_000_000,
            offset: OffsetLimits::default(),
            max_samples: 1_000_000,
            max_parts: 10_000,
        }
    }
}

/// A part's geometry, in the workpiece frame.
#[derive(Debug, Clone, Copy)]
pub enum Part<'a> {
    /// The curves of a 2D drawing, every curve of the file in its order (as `Context::planar`).
    Drawing(&'a [Polyline]),
    /// A 3D part (STL, 3MF, or STEP after tessellation).
    Mesh(&'a Mesh),
}

/// How an outline is made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// The setup's tool axis: the outline is the part seen along it.
    pub axis: UnitVec3,
    /// How far (mm) the outline is grown: half the separation between parts, finite, at least 0
    /// and at most [`MAX_GROW`].
    pub grow: f64,
    pub limits: Limits,
}

/// A part's outline: regions with holes in the plane normal to `axis` (for +Z, the workpiece
/// frame's XY plane), disjoint, largest first, never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub axis: UnitVec3,
    pub regions: Vec<Region>,
}

/// The outline of `part` seen along `params.axis`, grown by `params.grow`. Errors are at
/// `pointer` (the part's): `unsupported_axis_mode` for an axis other than +Z, `invalid_value`
/// for a growth that is NaN, infinite, negative or above [`MAX_GROW`] and for a part that
/// covers no area along the axis (a drawing without closed curves, a mesh of vertical or
/// degenerate triangles only), `unsupported` for an open curve outside the outline, `too_large`
/// past a limit and `cancelled` once `cancel` is set.
pub fn outline(
    part: Part<'_>,
    params: &Params,
    cancel: &Cancel,
    pointer: &str,
) -> Result<Outline, StrategyError> {
    if params.axis != UnitVec3::Z {
        let a = params.axis.get();
        return Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            pointer,
            format!(
                "nesting outlines are seen along the tool axis +Z only; the setup's axis is \
                 ({}, {}, {})",
                a.x, a.y, a.z
            ),
        ));
    }
    let g = params.grow;
    if !g.is_finite() || !(0.0..=MAX_GROW).contains(&g) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            pointer,
            format!(
                "the outline's growth (half the separation between parts) must be a number from \
                 0 to {MAX_GROW} mm, not {g}"
            ),
        ));
    }
    checkpoint(cancel, pointer)?;
    let lim = &params.limits;
    let geo = |e: GeomError| geom_error(e, pointer);
    let regions = match part {
        Part::Drawing(curves) => {
            let mut idx = Vec::new();
            let mut loops = Vec::new();
            for (i, c) in curves.iter().enumerate() {
                if c.is_closed() {
                    idx.push(i);
                    loops.push(c.clone());
                }
            }
            let s =
                regions_from_loops(&loops).map_err(|e| loops_failure(e, &idx, &loops, pointer))?;
            let Some(bb) = boxed(&s) else {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    pointer,
                    "the drawing has no closed curves, so it covers no area to nest",
                ));
            };
            let grown = if g > 0.0 {
                let c = difference(
                    &[rect(bb, 2.0 * g + 2.0 * FRAME).map_err(geo)?],
                    &s,
                    lim.offset,
                )
                .map_err(geo)?;
                checkpoint(cancel, pointer)?;
                grow_from_complement(&c, bb, g, lim, cancel, pointer)?
            } else {
                s
            };
            let out = finish(grown);
            let open: Vec<(usize, &Polyline)> = curves
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.is_closed())
                .collect();
            check_open(&open, &out, lim, cancel, pointer)?;
            out
        }
        Part::Mesh(mesh) => {
            let n = mesh.triangle_count();
            if n > lim.max_triangles {
                return Err(StrategyError::new(
                    code::TOO_LARGE,
                    pointer,
                    format!(
                        "the part has {n} triangles; its outline is made for at most {}",
                        lim.max_triangles
                    ),
                ));
            }
            let one_way = faces_one_way(mesh);
            checkpoint(cancel, pointer)?;
            let (tris, kept) = project(mesh, one_way);
            let bb = tris
                .iter()
                .filter_map(|t| Aabb2::from_points(t.iter().copied()))
                .reduce(Aabb2::union);
            let Some(bb) = bb else {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    pointer,
                    "the part covers no area seen along the tool axis: every triangle of its \
                     mesh is vertical or degenerate",
                ));
            };
            let frame = rect(bb, 2.0 * g + 2.0 * FRAME).map_err(geo)?;
            let c = if one_way {
                let boundary = contour(mesh, &kept);
                checkpoint(cancel, pointer)?;
                material::subtract_cover(&[frame], boundary, &tris, lim.max_segments, cancel)
            } else {
                material::subtract(&[frame], &tris, &[], lim.max_segments, cancel)
            }
            .map_err(|e| match e {
                material::SubtractError::Geom(e) => geo(e),
                material::SubtractError::Cancelled => crate::cancelled(pointer),
            })?;
            checkpoint(cancel, pointer)?;
            finish(grow_from_complement(&c, bb, g, lim, cancel, pointer)?)
        }
    };
    if regions.is_empty() {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            pointer,
            "the part covers no area seen along the tool axis",
        ));
    }
    Ok(Outline {
        axis: params.axis,
        regions,
    })
}

/// S ⊕ g from the complement `c` = R − S of the outline S, whose box is `bb`, in the rectangle
/// R of `bb` grown by 2g + 2·[`FRAME`]: `c` shrunk by g, taken from `bb` grown by g + [`FRAME`]
/// (inside R ⊖ g, around S ⊕ g).
fn grow_from_complement(
    c: &[Region],
    bb: Aabb2,
    g: f64,
    lim: &Limits,
    cancel: &Cancel,
    pointer: &str,
) -> Result<Vec<Region>, StrategyError> {
    let geo = |e: GeomError| geom_error(e, pointer);
    let mut shrunk = Vec::new();
    if g > 0.0 {
        for face in c {
            checkpoint(cancel, pointer)?;
            shrunk.extend(face.offset(-g, lim.offset).map_err(geo)?);
        }
    } else {
        shrunk = c.to_vec();
    }
    checkpoint(cancel, pointer)?;
    let out = difference(&[rect(bb, g + FRAME).map_err(geo)?], &shrunk, lim.offset).map_err(geo)?;
    checkpoint(cancel, pointer)?;
    Ok(out)
}

/// The regions with area, largest first (a stable order: equal areas keep theirs).
fn finish(mut regions: Vec<Region>) -> Vec<Region> {
    regions.retain(|r| r.area() > MIN_AREA);
    regions.sort_by(|a, b| b.area().total_cmp(&a.area()));
    regions
}

fn boxed(regions: &[Region]) -> Option<Aabb2> {
    regions.iter().map(Region::bbox).reduce(Aabb2::union)
}

fn geom_error(e: GeomError, pointer: &str) -> StrategyError {
    let c = match e {
        GeomError::TooComplex { .. } | GeomError::TooManyPoints { .. } => code::TOO_LARGE,
        _ => code::INVALID_VALUE,
    };
    StrategyError::new(c, pointer, format!("the part's outline was not found: {e}"))
}

/// The rectangle `bb` grown by `margin` on every side.
fn rect(bb: Aabb2, margin: f64) -> Result<Region, GeomError> {
    let (a, b) = (
        bb.min - Vec2::new(margin, margin),
        bb.max + Vec2::new(margin, margin),
    );
    let outer = Polyline::new(
        vec![
            Vertex::line(a),
            Vertex::line(Vec2::new(b.x, a.y)),
            Vertex::line(b),
            Vertex::line(Vec2::new(a.x, b.y)),
        ],
        true,
    )
    .and_then(|p| Region::new(p, Vec::new()))?;
    Ok(outer)
}

/// Whether `mesh` is closed with all its triangles facing one way: every directed edge of a
/// triangle with three different corners is used once, and its reverse once.
fn faces_one_way(mesh: &Mesh) -> bool {
    let mut edges: Vec<(u32, u32)> = Vec::with_capacity(mesh.triangle_count().saturating_mul(3));
    for t in mesh.triangles() {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            continue;
        }
        edges.extend([(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]);
    }
    if edges.is_empty() {
        return false;
    }
    edges.sort_unstable();
    if edges.windows(2).any(|w| w.first() == w.get(1)) {
        return false;
    }
    edges
        .iter()
        .all(|&(a, b)| edges.binary_search(&(b, a)).is_ok())
}

/// The triangles' projections onto the plane with area: those facing +Z (counter-clockwise
/// seen from above) when `one_way`, else all; and for each triangle of the mesh whether it is
/// one of them.
fn project(mesh: &Mesh, one_way: bool) -> (Vec<Vec<Vec2>>, Vec<bool>) {
    let mut out = Vec::new();
    let mut kept = Vec::with_capacity(mesh.triangle_count());
    for i in 0..mesh.triangle_count() {
        let Some(c) = mesh.triangle(i) else {
            kept.push(false);
            continue;
        };
        let ring: Vec<Vec2> = c.iter().map(|p| p.xy()).collect();
        let (Some(&a), Some(&b), Some(&d)) = (ring.first(), ring.get(1), ring.get(2)) else {
            kept.push(false);
            continue;
        };
        let area = 0.5 * (b - a).cross(d - a);
        let keep = if one_way {
            area > MIN_AREA
        } else {
            area.abs() > MIN_AREA
        };
        kept.push(keep);
        if keep {
            out.push(ring);
        }
    }
    (out, kept)
}

/// The boundary of the triangles marked `kept` on the mesh, projected: closed rings of their
/// directed edges whose reverse no kept triangle uses. On a mesh whose triangles face one way,
/// two kept triangles that share an edge project to opposite sides of it, so the boundary of
/// the union of the kept projections lies on these rings. A walk that cannot go on closes its
/// ring where it stands; a ring too many only splits faces of the arrangement, which are
/// labelled one by one.
fn contour(mesh: &Mesh, kept: &[bool]) -> Vec<Vec<Vec2>> {
    let mut edges: Vec<(u32, u32)> = Vec::new();
    for (t, &k) in mesh.triangles().iter().zip(kept) {
        if k {
            edges.extend([(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]);
        }
    }
    edges.sort_unstable();
    let open: Vec<(u32, u32)> = edges
        .iter()
        .copied()
        .filter(|&(a, b)| edges.binary_search(&(b, a)).is_err())
        .collect();
    let at = |i: u32| mesh.vertices().get(i as usize).map(|p| p.xy());
    let mut used = vec![false; open.len()];
    let mut rings = Vec::new();
    for start in 0..open.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut ring = Vec::new();
        let mut next = Some(start);
        // Each step uses an edge, so the walk ends.
        while let Some(((a, b), u)) = next.and_then(|e| open.get(e).copied().zip(used.get_mut(e))) {
            *u = true;
            ring.extend(at(a));
            // The next unused edge from `b`.
            let from = open.partition_point(|&(x, _)| x < b);
            next = (from..open.len())
                .take_while(|&k| open.get(k).is_some_and(|&(x, _)| x == b))
                .find(|&k| !used.get(k).copied().unwrap_or(true));
        }
        if ring.len() >= 2 {
            rings.push(ring);
        }
    }
    rings
}

/// Checks that every open curve lies in the outline: its points at most [`SAMPLE`] apart are
/// each inside a region or within [`ON_BOUNDARY`] of its boundary.
fn check_open(
    open: &[(usize, &Polyline)],
    outline: &[Region],
    lim: &Limits,
    cancel: &Cancel,
    pointer: &str,
) -> Result<(), StrategyError> {
    if open.is_empty() {
        return Ok(());
    }
    let geo = |e: GeomError| geom_error(e, pointer);
    let mut rings: Vec<(Aabb2, &Region, Vec<Vec<Vec2>>)> = Vec::new();
    for r in outline {
        let ring = std::iter::once(r.outer())
            .chain(r.holes())
            .map(|b| b.linearize(CHORD_TOL, lim.max_samples))
            .collect::<Result<Vec<_>, _>>()
            .map_err(geo)?;
        let bb = r.bbox();
        let pad = Vec2::new(ON_BOUNDARY, ON_BOUNDARY);
        rings.push((
            Aabb2 {
                min: bb.min - pad,
                max: bb.max + pad,
            },
            r,
            ring,
        ));
    }
    let covered = |p: Vec2| {
        rings.iter().any(|(bb, r, ring)| {
            bb.contains(p) && (r.contains(p) || near_rings(ring, p, ON_BOUNDARY))
        })
    };
    let too_many = || {
        StrategyError::new(
            code::TOO_LARGE,
            pointer,
            format!(
                "the drawing's open curves need more than {} points checked against the outline",
                lim.max_samples
            ),
        )
    };
    let mut count = 0usize;
    for &(i, c) in open {
        let pts = c.linearize(1e-4, lim.max_samples).map_err(geo)?;
        let mut check = |p: Vec2| -> Result<(), StrategyError> {
            if count.is_multiple_of(PER_CHECK) {
                checkpoint(cancel, pointer)?;
            }
            count = count.checked_add(1).ok_or_else(too_many)?;
            if count > lim.max_samples {
                return Err(too_many());
            }
            if covered(p) {
                Ok(())
            } else {
                Err(StrategyError::new(
                    code::UNSUPPORTED,
                    pointer,
                    format!(
                        "contour {no} is open and leaves the part's outline at {}: the outline is \
                         the drawing's closed regions, and an open curve machined outside them \
                         would be cut where nesting may place another part",
                        crate::place(p),
                        no = crate::contour_number(i)
                    ),
                ))
            }
        };
        for w in pts.windows(2) {
            let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
                continue;
            };
            let steps = ((b - a).length() / SAMPLE).ceil();
            if steps.is_nan() || steps > lim.max_samples as f64 {
                return Err(too_many());
            }
            let steps = (steps as usize).max(1);
            for k in 0..steps {
                check(a + (b - a) * (k as f64 / steps as f64))?;
            }
        }
        if let Some(&last) = pts.last() {
            check(last)?;
        }
    }
    Ok(())
}

/// Whether `p` lies within `eps` of a segment of the closed rings.
fn near_rings(rings: &[Vec<Vec2>], p: Vec2, eps: f64) -> bool {
    rings.iter().any(|ring| {
        let n = ring.len();
        (0..n).any(|i| {
            let (Some(&a), Some(&b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                return false;
            };
            seg_dist(p, a, b) <= eps
        })
    })
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Where a part's outline is placed: turned by `angle_deg` (degrees, counter-clockwise seen
/// from the tip of the outline's axis) about the origin of its plane, then moved by `offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub angle_deg: f64,
    pub offset: Vec2,
}

/// A part's outline at its placement; `pointer` names it in errors (an instance of the job).
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub outline: &'a Outline,
    pub placement: Placement,
    pub pointer: &'a str,
}

/// Checks that no placed part reaches into a hole of another (by more than 1e-6 mm² of area):
/// the packer (jagua-rs 1.0) places no part in another's holes, so such a placement is
/// `unsupported`, reported at the part inside, naming the part around it and a point of the
/// overlap. A part's own pieces in its own holes are one rigid part and not checked. A
/// placement that is not finite is `invalid_value` at its part; an outline along another axis
/// than +Z is `unsupported_axis_mode`; more than `limits.max_parts` parts are `too_large` at
/// `pointer` (the list's), and `cancelled` is there too.
pub fn check_holes(
    parts: &[Placed<'_>],
    limits: &Limits,
    cancel: &Cancel,
    pointer: &str,
) -> Result<(), StrategyError> {
    if parts.len() > limits.max_parts {
        return Err(StrategyError::new(
            code::TOO_LARGE,
            pointer,
            format!(
                "{} parts to check; at most {} are checked for parts in other parts' holes",
                parts.len(),
                limits.max_parts
            ),
        ));
    }
    let mut placed: Vec<Vec<Region>> = Vec::with_capacity(parts.len());
    for (k, p) in parts.iter().enumerate() {
        if k.is_multiple_of(PER_CHECK) {
            checkpoint(cancel, pointer)?;
        }
        if p.outline.axis != UnitVec3::Z {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                p.pointer,
                "nesting outlines are seen along the tool axis +Z only",
            ));
        }
        let pl = p.placement;
        if !pl.angle_deg.is_finite() || !pl.offset.is_finite() {
            return Err(StrategyError::new(
                code::INVALID_VALUE,
                p.pointer,
                format!(
                    "the placement (turned by {}°, moved by {}) is not finite",
                    pl.angle_deg, pl.offset
                ),
            ));
        }
        let moved = p
            .outline
            .regions
            .iter()
            .map(|r| place(r, pl))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                StrategyError::new(
                    code::INVALID_VALUE,
                    p.pointer,
                    format!("the outline at its placement is not valid: {e}"),
                )
            })?;
        placed.push(moved);
    }
    for (i, outer) in placed.iter().enumerate() {
        checkpoint(cancel, pointer)?;
        let around = parts.get(i).map_or("", |p| p.pointer);
        for hole in outer.iter().flat_map(|r| r.holes()) {
            let hb = hole.bbox();
            let Ok(hr) = Region::new(hole.clone(), Vec::new()) else {
                continue;
            };
            for (j, inner) in placed.iter().enumerate() {
                if j == i {
                    continue;
                }
                for q in inner {
                    if !overlap(hb, q.bbox()) {
                        continue;
                    }
                    let geo = |e: GeomError| geom_error(e, pointer);
                    let rest = difference(
                        std::slice::from_ref(&hr),
                        std::slice::from_ref(q),
                        limits.offset,
                    )
                    .map_err(geo)?;
                    let inside = hr.area() - rest.iter().map(Region::area).sum::<f64>();
                    if inside > MIN_OVERLAP {
                        let at = difference(std::slice::from_ref(&hr), &rest, limits.offset)
                            .ok()
                            .and_then(|o| boxed(&o))
                            .unwrap_or_else(|| q.bbox());
                        let at = (at.min + at.max) * 0.5;
                        return Err(StrategyError::new(
                            code::UNSUPPORTED,
                            parts.get(j).map_or(pointer, |p| p.pointer),
                            format!(
                                "this part reaches into a hole of the part at {around} (near \
                                 {at}): parts inside other parts' holes are not supported \
                                 (jagua-rs 1.0 nests no part there)"
                            ),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn overlap(a: Aabb2, b: Aabb2) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

/// `r` turned and moved by `pl` (a rigid motion keeps every arc's bulge).
fn place(r: &Region, pl: Placement) -> Result<Region, GeomError> {
    let (s, c) = m::sin_cos_deg(pl.angle_deg);
    let f = |p: Vec2| Vec2::new(c * p.x - s * p.y, s * p.x + c * p.y) + pl.offset;
    let curve = |b: &Polyline| {
        Polyline::new(
            b.vertices()
                .iter()
                .map(|v| Vertex::arc(f(v.p), v.bulge))
                .collect(),
            true,
        )
    };
    Region::new(
        curve(r.outer())?,
        r.holes().iter().map(curve).collect::<Result<Vec<_>, _>>()?,
    )
}

#[cfg(test)]
mod tests;
