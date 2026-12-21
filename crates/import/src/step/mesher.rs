//! PathCraft's tessellation of a solid (D52): every edge is sampled once, within the
//! tolerance, and both faces that use it take exactly those samples, so the shell closes by
//! construction; every face is meshed in its surface's parameter domain against its edges'
//! samples and refined until its triangles lie within the tolerance of the surface.
//!
//! Source: the chord error of a curve with `|C''| <= M` over a parameter step `h` is at most
//! `M h² / 8` (Taylor's theorem about the chord's ends; e.g. Piegl and Tiller, "The NURBS
//! Book", §5.4 on curve subdivision); the face's bound is in `refine`. Edge sampling against
//! the needs of both faces follows the usual crack-free tessellation of B-reps: the edge is
//! the one place both faces meet, so it is divided once for both (e.g. S. Kumar and D.
//! Manocha, "Efficient rendering of trimmed NURBS surfaces", Computer-Aided Design 27(7),
//! 1995, §4).

use super::Limits;
use super::StepError;
use super::brep::Brep;
use super::brep::Loop;
use super::face;
use super::face::Mapped;
use super::face::Sample;
use super::geometry::Curve;
use super::geometry::Surface;
use super::model::Index;
use super::refine::Mesh2;
use super::tessellate::EdgeLine;
use super::tessellate::FaceMesh;
use super::work::Work;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// How far (mm) the file's vertices may lie off their edges' curves and the edges off their
/// faces' surfaces: CAD systems model to about 1e-3 mm; more is an error, never a guess.
pub(super) const ON_MM: f64 = 0.05;
/// Rounds of finer edge sampling that faces may ask for.
const MAX_ROUNDS: usize = 12;
/// Samples of one edge.
const MAX_EDGE_SAMPLES: usize = 1 << 20;

/// An edge's samples from its start to its end vertex: curve parameters and point indices.
#[derive(Debug, Clone, PartialEq)]
struct Samples {
    t: Vec<f64>,
    idx: Vec<usize>,
    /// A line edge: the samples lie on the segment between the vertices (t from 0 to 1).
    line: bool,
}

/// The solid's faces meshed, in shell order, in the file's units. `tol` and `scale`: the
/// tolerance in file units and millimetres per file unit.
pub(super) fn solid(
    index: &Index<'_>,
    brep: &Brep,
    angle: Option<f64>,
    tol: f64,
    scale: f64,
    limits: &Limits,
    work: &mut Work,
) -> Result<(Vec<FaceMesh>, Vec<EdgeLine>), StepError> {
    let on = ON_MM / scale;
    let mut points: Vec<Vec3> = brep.vertices.iter().map(|v| v.1).collect();
    let mut curves = Vec::with_capacity(brep.edges.len());
    let mut samples = Vec::with_capacity(brep.edges.len());
    for e in &brep.edges {
        let curve = Curve::read(index, e.curve, 0)?;
        let s = sample_edge(e, &curve, &mut points, tol, on, scale, work)?;
        curves.push(curve);
        samples.push(s);
    }
    let mut surfaces: BTreeMap<u64, Surface> = BTreeMap::new();
    for f in &brep.faces {
        if let std::collections::btree_map::Entry::Vacant(slot) = surfaces.entry(f.surface) {
            slot.insert(Surface::read(index, f.surface, angle, work)?);
        }
    }
    let surface_of = |f: usize| {
        brep.faces
            .get(f)
            .and_then(|face| surfaces.get(&face.surface))
    };
    let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); brep.edges.len()];
    for (fi, f) in brep.faces.iter().enumerate() {
        for l in &f.loops {
            if let Loop::Edges { edges, .. } = l {
                for &(e, _) in edges {
                    if let Some(list) = edge_faces.get_mut(e)
                        && list.last() != Some(&fi)
                    {
                        list.push(fi);
                    }
                }
            }
        }
    }

    // Map the faces; divide the edges they need finer; again for the faces of those edges.
    let mut mapped: Vec<Option<Mapped>> = (0..brep.faces.len()).map(|_| None).collect();
    let mut dirty: BTreeSet<usize> = (0..brep.faces.len()).collect();
    for round in 0..=MAX_ROUNDS {
        let mut wanted: BTreeMap<usize, BTreeMap<usize, usize>> = BTreeMap::new();
        let mut first_face = None;
        for &fi in &dirty {
            let (Some(f), Some(s)) = (brep.faces.get(fi), surface_of(fi)) else {
                continue;
            };
            let loops = face_loops(f, &samples);
            let m = face::map(f.id, s, &loops, &points, tol, on, scale, work)?;
            for &(e, seg, pieces) in &m.requests {
                let slot = wanted.entry(e).or_default().entry(seg).or_insert(1);
                *slot = (*slot).max(pieces);
                first_face.get_or_insert(f.id);
            }
            if let Some(slot) = mapped.get_mut(fi) {
                *slot = Some(m);
            }
        }
        if wanted.is_empty() {
            break;
        }
        if round == MAX_ROUNDS {
            return Err(StepError::Tessellation {
                face: first_face.unwrap_or(brep.shell),
                message: format!("its edges still need finer sampling after {MAX_ROUNDS} rounds"),
            });
        }
        dirty.clear();
        for (e, segs) in wanted {
            let (Some(s), Some(curve)) = (samples.get_mut(e), curves.get(e)) else {
                continue;
            };
            let id = brep.edges.get(e).map_or(brep.shell, |x| x.id);
            // From the last segment back, so the earlier ones keep their numbers.
            for (&seg, &pieces) in segs.iter().rev() {
                split(s, id, seg, pieces, curve, &mut points, work)?;
            }
            if s.t.len() > MAX_EDGE_SAMPLES {
                return Err(StepError::TooLarge {
                    what: "samples of one edge",
                    limit: MAX_EDGE_SAMPLES,
                });
            }
            dirty.extend(edge_faces.get(e).into_iter().flatten().copied());
        }
        if points.len() > limits.max_triangles {
            return Err(StepError::TooLarge {
                what: "points of the tessellation",
                limit: limits.max_triangles,
            });
        }
    }

    let mut out = Vec::with_capacity(brep.faces.len());
    let mut triangles = 0usize;
    for (fi, f) in brep.faces.iter().enumerate() {
        let (Some(s), Some(Some(m))) = (surface_of(fi), mapped.get(fi)) else {
            return Err(StepError::Tessellation {
                face: f.id,
                message: "it was not mapped".into(),
            });
        };
        let vertex_loops: Vec<usize> = f
            .loops
            .iter()
            .filter_map(|l| match l {
                Loop::Vertex { vertex, .. } => Some(*vertex),
                Loop::Edges { .. } => None,
            })
            .collect();
        let dom = face::domain(
            f.id,
            s,
            m,
            &vertex_loops,
            f.same_sense,
            tol,
            &mut points,
            work,
        )?;
        // The triangulation's errors name no face; this one is it.
        let fail = |e: StepError| match e {
            StepError::Tessellation { message, .. } => StepError::Tessellation {
                face: f.id,
                message,
            },
            other => other,
        };
        let scale2 = param_scale(s, &dom.uv, work)?;
        let mut mesh =
            Mesh2::new(dom.uv.clone(), scale2, &dom.outer, &dom.holes, work).map_err(fail)?;
        let room = limits.max_triangles.saturating_sub(triangles) / 2;
        mesh.refine(&m.bound, tol, room, work).map_err(fail)?;
        let positions: Vec<[f64; 3]> = mesh
            .uv
            .iter()
            .enumerate()
            .map(|(i, p)| {
                // A boundary point is a sample of the face's edges; a missing one is a bug of
                // the tessellation, said as an error naming the face, never a point made up.
                let q = match dom.idx.get(i) {
                    Some(&k) => points
                        .get(k)
                        .copied()
                        .ok_or_else(|| StepError::Tessellation {
                            face: f.id,
                            message: format!(
                                "boundary sample {k} is not a point of the tessellation"
                            ),
                        })?,
                    None => s.point(p.x, p.y),
                };
                Ok([q.x, q.y, q.z])
            })
            .collect::<Result<_, StepError>>()?;
        work.charge(positions.len() as u64)?;
        // Counter-clockwise in (u, v) is along Su × Sv; outward is the face normal where the
        // shell uses the face as it is.
        let outward = f.same_sense == f.orientation;
        let tris: Vec<[usize; 3]> = mesh
            .triangles()
            .map(|[a, b, c]| {
                let (a, b, c) = (a as usize, b as usize, c as usize);
                if outward { [a, b, c] } else { [a, c, b] }
            })
            .collect();
        triangles = triangles.saturating_add(tris.len());
        if triangles > limits.max_triangles {
            return Err(StepError::TooLarge {
                what: "triangles",
                limit: limits.max_triangles,
            });
        }
        out.push(FaceMesh {
            positions,
            triangles: tris,
        });
    }
    // Every edge's final samples: the points both of its faces' meshes use. A sample is a
    // point the sampling added, so a missing one is a bug of the tessellation, said as an error
    // naming the edge, never a point made up.
    let mut lines = Vec::with_capacity(samples.len());
    for ((s, faces), e) in samples.iter().zip(edge_faces).zip(&brep.edges) {
        let points = s
            .idx
            .iter()
            .map(|&k| {
                points
                    .get(k)
                    .map(|q| [q.x, q.y, q.z])
                    .ok_or_else(|| StepError::Tessellation {
                        face: e.id,
                        message: format!("edge sample {k} is not a point of the tessellation"),
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        lines.push(EdgeLine { points, faces });
    }
    Ok((out, lines))
}

/// The boundary samples of each edge loop of a face, in loop order; each sample names the
/// edge segment from it to the next.
fn face_loops(f: &super::brep::Face, samples: &[Samples]) -> Vec<Vec<Sample>> {
    let mut out = Vec::new();
    for l in &f.loops {
        let Loop::Edges { edges, .. } = l else {
            continue;
        };
        let mut lp = Vec::new();
        for &(e, forward) in edges {
            let Some(s) = samples.get(e) else { continue };
            let n = s.idx.len();
            if forward {
                for k in 0..n.saturating_sub(1) {
                    if let Some(&p) = s.idx.get(k) {
                        lp.push(Sample { p, edge: e, seg: k });
                    }
                }
            } else {
                for k in (1..n).rev() {
                    if let Some(&p) = s.idx.get(k) {
                        lp.push(Sample {
                            p,
                            edge: e,
                            seg: k - 1,
                        });
                    }
                }
            }
        }
        out.push(lp);
    }
    out
}

/// Divides the segment `seg` of the edge `edge` (its STEP id) into `pieces`. The segment and
/// its end points come from the edge's own sampling, so a missing one is a bug of the
/// tessellation, said as an error naming the edge, never a point made up.
fn split(
    s: &mut Samples,
    edge: u64,
    seg: usize,
    pieces: usize,
    curve: &Curve,
    points: &mut Vec<Vec3>,
    work: &mut Work,
) -> Result<(), StepError> {
    let missing = |what: &str| StepError::Tessellation {
        face: edge,
        message: format!("edge segment {seg} has no {what}"),
    };
    let (Some(&t0), Some(&t1), Some(&i0), Some(&i1)) = (
        s.t.get(seg),
        s.t.get(seg.saturating_add(1)),
        s.idx.get(seg),
        s.idx.get(seg.saturating_add(1)),
    ) else {
        return Err(missing("ends"));
    };
    let (Some(&p0), Some(&p1)) = (points.get(i0), points.get(i1)) else {
        return Err(missing("end points in the tessellation"));
    };
    work.charge(pieces as u64)?;
    let mut ts = Vec::with_capacity(pieces);
    let mut ids = Vec::with_capacity(pieces);
    for k in 1..pieces {
        let t = t0 + (t1 - t0) * (k as f64 / pieces as f64);
        let p = if s.line {
            p0 + (p1 - p0) * (k as f64 / pieces as f64)
        } else {
            curve.point(t)
        };
        points.push(p);
        ts.push(t);
        ids.push(points.len() - 1);
    }
    s.t.splice(seg + 1..seg + 1, ts);
    s.idx.splice(seg + 1..seg + 1, ids);
    Ok(())
}

/// Samples an edge from its start to its end vertex within `tol` (half of it, so the faces'
/// own bounds have room): the vertices themselves at the ends, the curve's points between.
#[allow(clippy::too_many_arguments)]
fn sample_edge(
    e: &super::brep::Edge,
    curve: &Curve,
    points: &mut Vec<Vec3>,
    tol: f64,
    on: f64,
    scale: f64,
    work: &mut Work,
) -> Result<Samples, StepError> {
    let (Some(&p0), Some(&p1)) = (points.get(e.v.0), points.get(e.v.1)) else {
        return Err(StepError::Malformed {
            id: Some(e.id),
            message: "the edge's vertices are missing".into(),
        });
    };
    if let Curve::Line { .. } = curve {
        return Ok(Samples {
            t: vec![0.0, 1.0],
            idx: vec![e.v.0, e.v.1],
            line: true,
        });
    }
    let off = |d: f64| StepError::Tessellation {
        face: e.id,
        message: format!(
            "the edge's vertex lies {:.4} mm off its curve (more than {} mm)",
            d * scale,
            on * scale
        ),
    };
    let (mut a, da) = curve.invert(p0, work)?;
    let (mut b, db) = curve.invert(p1, work)?;
    if da > on {
        return Err(off(da));
    }
    if db > on {
        return Err(off(db));
    }
    let closed = e.v.0 == e.v.1;
    match (curve.period(), curve.domain()) {
        (Some(p), _) => {
            // From a to b in the edge's direction along the curve: at most one period on, a
            // whole one for a closed edge.
            let ahead = (b - a).rem_euclid(p);
            let ahead = if closed || ahead <= 0.0 || ahead.is_nan() {
                p
            } else {
                ahead
            };
            b = if e.same_sense {
                a + ahead.min(p)
            } else {
                let back = (a - b).rem_euclid(p);
                let back = if closed || back <= 0.0 || back.is_nan() {
                    p
                } else {
                    back
                };
                a - back.min(p)
            };
        }
        (None, Some((lo, hi))) => {
            if closed {
                if (curve.point(lo) - p0).length() > on || (curve.point(hi) - p0).length() > on {
                    return Err(StepError::Unsupported {
                        id: Some(e.id),
                        what: "a closed edge that does not start at its curve's start".into(),
                    });
                }
                (a, b) = if e.same_sense { (lo, hi) } else { (hi, lo) };
            }
            if (b > a) != e.same_sense || a == b {
                return Err(StepError::Malformed {
                    id: Some(e.id),
                    message: "the edge runs against the sense its curve gives".into(),
                });
            }
        }
        (None, None) => {
            return Err(StepError::Unsupported {
                id: Some(e.id),
                what: "an edge on an unbounded curve other than a line".into(),
            });
        }
    }
    let (lo, hi) = (a.min(b), a.max(b));
    let mut cuts = vec![lo];
    cuts.extend(curve.breaks(lo, hi));
    cuts.push(hi);
    let mut ts = vec![lo];
    let tol_e = tol / 2.0;
    for w in cuts.windows(2) {
        let [x, y] = w else { continue };
        let m = curve.d2_bound(*x, *y, work)?;
        let len = y - x;
        let mut n = ((len * (m / (8.0 * tol_e)).sqrt()).ceil() as usize).max(1);
        if curve.period().is_some() {
            n = n.max((len / (std::f64::consts::PI / 4.0)).ceil() as usize);
        }
        if n > MAX_EDGE_SAMPLES || ts.len() + n > MAX_EDGE_SAMPLES {
            return Err(StepError::TooLarge {
                what: "samples of one edge",
                limit: MAX_EDGE_SAMPLES,
            });
        }
        work.charge(n as u64)?;
        for k in 1..=n {
            ts.push(x + len * (k as f64 / n as f64));
        }
    }
    if !e.same_sense {
        ts.reverse();
    }
    let n = ts.len();
    let mut idx = Vec::with_capacity(n);
    for (k, &t) in ts.iter().enumerate() {
        if k == 0 {
            idx.push(e.v.0);
        } else if k + 1 == n {
            idx.push(e.v.1);
        } else {
            points.push(curve.point(t));
            idx.push(points.len() - 1);
        }
    }
    Ok(Samples {
        t: ts,
        idx,
        line: false,
    })
}

/// Mean lengths of `Su` and `Sv` over the domain's box: the scale that makes it roughly
/// isometric to the surface for the triangulation's predicates.
fn param_scale(s: &Surface, uv: &[Vec2], work: &mut Work) -> Result<Vec2, StepError> {
    let lo = uv
        .iter()
        .fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| m.min(*p));
    let hi = uv
        .iter()
        .fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| {
            m.max(*p)
        });
    work.charge(25)?;
    let (mut su, mut sv, mut n) = (0.0, 0.0, 0.0);
    for i in 0..5 {
        for j in 0..5 {
            let u = lo.x + (hi.x - lo.x) * f64::from(i) / 4.0;
            let v = lo.y + (hi.y - lo.y) * f64::from(j) / 4.0;
            let d = s.eval(u, v);
            su += d[1].length();
            sv += d[2].length();
            n += 1.0;
        }
    }
    let fix = |x: f64| if x > 0.0 && x.is_finite() { x } else { 1.0 };
    Ok(Vec2::new(fix(su / n), fix(sv / n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> (Samples, Curve, Vec<Vec3>) {
        let s = Samples {
            t: vec![0.0, 1.0],
            idx: vec![0, 1],
            line: true,
        };
        let curve = Curve::Line {
            p: Vec3::new(0.0, 0.0, 0.0),
            d: Vec3::new(1.0, 0.0, 0.0),
        };
        (
            s,
            curve,
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
        )
    }

    fn message(r: Result<(), StepError>) -> (u64, String) {
        match r {
            Err(StepError::Tessellation { face, message }) => (face, message),
            other => panic!("expected a tessellation error, got {other:?}"),
        }
    }

    /// A line edge splits into its pieces, each a point on the segment.
    #[test]
    fn split_divides_a_segment() {
        let (mut s, curve, mut points) = line();
        split(&mut s, 7, 0, 4, &curve, &mut points, &mut Work::new(1000)).unwrap();
        assert_eq!(s.t, [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(s.idx, [0, 2, 3, 4, 1]);
        assert_eq!(points.get(3).copied(), Some(Vec3::new(0.5, 0.0, 0.0)));
    }

    /// A segment past the edge's samples is an error naming the edge, never a request skipped.
    #[test]
    fn split_of_a_segment_past_the_samples_is_an_error() {
        let (mut s, curve, mut points) = line();
        let r = split(&mut s, 7, 1, 2, &curve, &mut points, &mut Work::new(1000));
        let (edge, msg) = message(r);
        assert_eq!(edge, 7);
        assert!(msg.contains("edge segment 1 has no ends"), "{msg}");
        assert_eq!(s.t.len(), 2);
    }

    /// A sample whose point is missing is an error naming the edge, never a point at the origin.
    #[test]
    fn split_of_a_segment_without_its_points_is_an_error() {
        let (mut s, curve, mut points) = line();
        s.idx = vec![0, 5];
        let r = split(&mut s, 7, 0, 2, &curve, &mut points, &mut Work::new(1000));
        let (edge, msg) = message(r);
        assert_eq!(edge, 7);
        assert!(
            msg.contains("has no end points in the tessellation"),
            "{msg}"
        );
        assert_eq!(points.len(), 2);
    }
}
