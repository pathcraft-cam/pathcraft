//! The topology of a solid as PathCraft reads it from the file: its vertices, edges (each with
//! its curve and sense), faces (surface, sense, orientation in the shell) and their loops, and
//! the check that truck's B-rep of the same solid agrees with it vertex for vertex, edge for
//! edge and loop for loop (truck drops what it cannot convert without saying so, which shifts
//! the indices of everything after it).
//!
//! Source: ISO 10303-42 §5 (topology schema): `vertex_point`, `edge_curve` (`same_sense`),
//! `oriented_edge`, `edge_loop` (its edges connect head to tail), `vertex_loop`, `face_bound`
//! and `face_outer_bound` (`orientation`), `advanced_face` and `face_surface` (`same_sense`),
//! `oriented_face`, `closed_shell` and `oriented_closed_shell`.

use super::StepError;
use super::model::Index;
use super::model::Solid;
use super::model::arg;
use super::model::arg_ref;
use super::model::face_record;
use super::model::ref_list;
use super::model::vertex_point;
use pathcraft_geom::Vec3;
use std::collections::BTreeMap;
use truck_stepio::r#in::ruststep::ast::Parameter;
use truck_stepio::r#in::ruststep::ast::Record;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Edge {
    pub id: u64,
    /// Start and end vertex (indices into [`Brep::vertices`]).
    pub v: (usize, usize),
    pub curve: u64,
    /// The edge runs along its curve's parameter (`.T.`) or against it.
    pub same_sense: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Loop {
    /// Edges in loop order, each `true` where the loop runs from its start to its end vertex.
    Edges {
        bound: u64,
        edges: Vec<(usize, bool)>,
    },
    /// A single vertex (a cone's apex, a sphere's pole).
    Vertex { bound: u64, vertex: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Face {
    pub id: u64,
    pub surface: u64,
    /// The face normal is the surface normal (`.T.`) or its opposite.
    pub same_sense: bool,
    /// The shell uses the face as it is (`false` through an `ORIENTED_FACE .F.` or a reversed
    /// shell); the solid's outward normal is the face normal where this is true.
    pub orientation: bool,
    pub loops: Vec<Loop>,
}

/// One solid's shell: vertices and edges in order of first use (faces in shell order, their
/// bounds and edges in order), which is the order truck numbers them in.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Brep {
    pub shell: u64,
    pub vertices: Vec<(u64, Vec3)>,
    /// Vertices that only vertex loops use come after the ones the edges use.
    pub edge_vertices: usize,
    pub edges: Vec<Edge>,
    pub faces: Vec<Face>,
}

fn flag(id: u64, r: &Record, i: usize) -> Result<bool, StepError> {
    match arg(id, r, i)? {
        Parameter::Enumeration(e) if e == "T" => Ok(true),
        Parameter::Enumeration(e) if e == "F" => Ok(false),
        _ => Err(super::model::malformed(id, r, i, "a boolean (.T. or .F.)")),
    }
}

impl Brep {
    pub(super) fn read(index: &Index<'_>, solid: &Solid) -> Result<Brep, StepError> {
        let mut vertex_ix: BTreeMap<u64, usize> = BTreeMap::new();
        let mut vertices = Vec::new();
        let mut edge_ix: BTreeMap<u64, usize> = BTreeMap::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut faces = Vec::new();
        let mut loop_vertices: Vec<(u64, u64)> = Vec::new(); // (bound, vertex id)
        for &f in &solid.faces {
            let fi = index.get(f)?;
            let oriented = match fi.simple("ORIENTED_FACE") {
                Some(o) => flag(f, o, 3)?,
                None => true,
            };
            let (fid, fr) = face_record(index, f)?;
            let surface = arg_ref(fid, fr, 2)?;
            let same_sense = flag(fid, fr, 3)?;
            let mut loops = Vec::new();
            for bound in ref_list(fid, fr, 1)? {
                let bi = index.get(bound)?;
                let br = bi
                    .simple("FACE_OUTER_BOUND")
                    .or_else(|| bi.simple("FACE_BOUND"))
                    .ok_or_else(|| StepError::Unsupported {
                        id: Some(bound),
                        what: format!("the face bound {}", bi.name()),
                    })?;
                let lp = arg_ref(bound, br, 1)?;
                let sense = flag(bound, br, 2)?;
                let li = index.get(lp)?;
                if let Some(vl) = li.simple("VERTEX_LOOP") {
                    loop_vertices.push((bound, arg_ref(lp, vl, 1)?));
                    loops.push(Loop::Vertex { bound, vertex: 0 });
                    continue;
                }
                let el = li
                    .simple("EDGE_LOOP")
                    .ok_or_else(|| StepError::Unsupported {
                        id: Some(lp),
                        what: format!("the loop {}", li.name()),
                    })?;
                let mut list = Vec::new();
                for oe in ref_list(lp, el, 1)? {
                    let oi = index.get(oe)?;
                    let (edge, forward) = match oi.simple("ORIENTED_EDGE") {
                        Some(o) => (arg_ref(oe, o, 3)?, flag(oe, o, 4)?),
                        None => (oe, true),
                    };
                    let ei = index.get(edge)?;
                    let er = ei
                        .simple("EDGE_CURVE")
                        .ok_or_else(|| StepError::Unsupported {
                            id: Some(edge),
                            what: format!("the edge {}", ei.name()),
                        })?;
                    let mut vix = |vid: u64| -> Result<usize, StepError> {
                        if let Some(&i) = vertex_ix.get(&vid) {
                            return Ok(i);
                        }
                        let i = vertices.len();
                        vertices.push((vid, vertex_point(index, vid)?));
                        vertex_ix.insert(vid, i);
                        Ok(i)
                    };
                    let a = vix(arg_ref(edge, er, 1)?)?;
                    let b = vix(arg_ref(edge, er, 2)?)?;
                    let ix = match edge_ix.get(&edge) {
                        Some(&i) => i,
                        None => {
                            let i = edges.len();
                            edges.push(Edge {
                                id: edge,
                                v: (a, b),
                                curve: arg_ref(edge, er, 3)?,
                                same_sense: flag(edge, er, 4)?,
                            });
                            edge_ix.insert(edge, i);
                            i
                        }
                    };
                    // A reversed bound reverses every edge of the loop and their order.
                    list.push((ix, forward == sense));
                }
                if !sense {
                    list.reverse();
                }
                check_connected(lp, &edges, &list)?;
                loops.push(Loop::Edges { bound, edges: list });
            }
            faces.push(Face {
                id: fid,
                surface,
                same_sense,
                orientation: oriented != solid.reversed,
                loops,
            });
        }
        let edge_vertices = vertices.len();
        // Vertex loops last, in order.
        let mut k = 0;
        for face in &mut faces {
            for l in &mut face.loops {
                if let Loop::Vertex { vertex, .. } = l {
                    let Some(&(_, vid)) = loop_vertices.get(k) else {
                        continue;
                    };
                    k += 1;
                    *vertex = match vertex_ix.get(&vid) {
                        Some(&i) => i,
                        None => {
                            let i = vertices.len();
                            vertices.push((vid, vertex_point(index, vid)?));
                            vertex_ix.insert(vid, i);
                            i
                        }
                    };
                }
            }
        }
        Ok(Brep {
            shell: solid.shell,
            vertices,
            edge_vertices,
            edges,
            faces,
        })
    }
}

/// Each edge of a loop ends where the next one starts, and the last where the first starts.
fn check_connected(lp: u64, edges: &[Edge], list: &[(usize, bool)]) -> Result<(), StepError> {
    let ends =
        |&(i, fwd): &(usize, bool)| edges.get(i).map(|e| if fwd { e.v } else { (e.v.1, e.v.0) });
    let n = list.len();
    for k in 0..n {
        let (Some(a), Some(b)) = (
            list.get(k).and_then(ends),
            list.get((k + 1) % n).and_then(ends),
        ) else {
            continue;
        };
        if a.1 != b.0 {
            return Err(StepError::Malformed {
                id: Some(lp),
                message: "the edges of the loop do not connect head to tail".into(),
            });
        }
    }
    Ok(())
}

/// A loop's edges: index and whether the loop uses it from its start to its end.
pub(super) type EdgeLoop = Vec<(usize, bool)>;

/// What truck's B-rep holds of one shell, in truck's numbering.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct TruckShell {
    pub vertices: Vec<[f64; 3]>,
    pub edges: Vec<(usize, usize)>,
    /// Each face's orientation and its edge loops (edge index, used forwards).
    pub faces: Vec<(bool, Vec<EdgeLoop>)>,
}

/// truck's B-rep of the shell agrees with PathCraft's reading: the same faces, vertices (at the
/// same points), edges between the same vertices, and loops of the same edges in the same
/// directions. truck numbers vertices and edges by first use, as [`Brep::read`] does.
pub(super) fn check_truck(brep: &Brep, truck: &TruckShell, solid: u64) -> Result<(), StepError> {
    let declared = brep.faces.len();
    if truck.faces.len() != declared {
        return Err(StepError::FacesMissing {
            declared,
            meshed: truck.faces.len(),
            first: None,
        });
    }
    let differ = |id: u64, what: &str| StepError::Conversion {
        id,
        message: format!("truck's B-rep differs from the file at {what}"),
    };
    if truck.vertices.len() != brep.edge_vertices {
        return Err(differ(solid, "the vertices (it dropped or added some)"));
    }
    for (&(id, p), q) in brep.vertices.iter().zip(&truck.vertices) {
        let q = Vec3::new(q[0], q[1], q[2]);
        if (p - q).length() > 1e-9 * (1.0 + p.length()) {
            return Err(differ(id, "this vertex"));
        }
    }
    if truck.edges.len() != brep.edges.len() {
        let first = brep
            .edges
            .iter()
            .zip(&truck.edges)
            .find(|(e, t)| e.v != **t)
            .map_or(solid, |(e, _)| e.id);
        return Err(differ(
            first,
            "the edges (it dropped some it cannot convert)",
        ));
    }
    for (e, t) in brep.edges.iter().zip(&truck.edges) {
        if e.v != *t {
            return Err(differ(e.id, "this edge"));
        }
    }
    for (f, (orientation, loops)) in brep.faces.iter().zip(&truck.faces) {
        let mine: Vec<&Vec<(usize, bool)>> = f
            .loops
            .iter()
            .filter_map(|l| match l {
                Loop::Edges { edges, .. } => Some(edges),
                Loop::Vertex { .. } => None,
            })
            .collect();
        if *orientation != f.orientation
            || mine.len() != loops.len()
            || mine.iter().zip(loops).any(|(a, b)| *a != b)
        {
            return Err(differ(f.id, "this face"));
        }
    }
    Ok(())
}
