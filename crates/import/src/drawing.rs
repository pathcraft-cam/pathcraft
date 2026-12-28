//! The result of a 2D import: closed loops and open curves in millimetres, plus the chaining of
//! loose pieces (lines, arcs, open polylines) into them.
//!
//! Source: endpoint chaining is the usual greedy contour assembly over a uniform grid of
//! endpoints (a spatial hash; e.g. de Berg et al., "Computational Geometry", 3rd ed., 2008,
//! ch. 5 and 10 on range searching), with ties broken by file order so the result is
//! deterministic.

use std::collections::BTreeMap;
use std::fmt;

use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::MIN_SEGMENT;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;

/// Pieces whose endpoints are this close (mm) are joined; the later endpoint snaps to the
/// earlier one.
pub const CHAIN_TOL: f64 = 1e-4;

/// A curve and the line of the file where its first piece starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub polyline: Polyline,
    pub line: usize,
}

/// Closed loops and open curves, in the order their first pieces appear in the file. Building
/// regions (nesting, intersections) is left to the boolean operations, which also handle loops
/// that cross.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub loops: Vec<Curve>,
    pub curves: Vec<Curve>,
    /// The page the file names, in the drawing's coordinates (mm), whatever the curves cover:
    /// an SVG's `width` × `height` from the `viewBox`'s corner, a DXF's drawing extents
    /// (`$EXTMIN`, `$EXTMAX`). `None` where the file names none (M2m.13).
    pub page: Option<Aabb2>,
}

impl Drawing {
    pub fn bbox(&self) -> Option<Aabb2> {
        self.loops
            .iter()
            .chain(&self.curves)
            .map(|c| c.polyline.bbox())
            .reduce(Aabb2::union)
    }
}

/// Something the import noticed and the user should see; `line` is 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

/// An open run of vertices from one entity; the last vertex's bulge is 0.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    pub vertices: Vec<Vertex>,
    pub line: usize,
}

/// A loop that was closed in the file itself (closed polyline, circle).
#[derive(Debug, Clone)]
pub(crate) struct Closed {
    pub vertices: Vec<Vertex>,
    pub line: usize,
}

/// Why chaining failed: a curve that cannot be represented, at an entity's line.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainError {
    pub line: usize,
    pub error: GeomError,
}

/// Gathers the curves of one file: counts vertices against a limit, merges duplicate vertices
/// and drops zero-length curves, each with a warning, then chains them.
pub(crate) struct Collector {
    pieces: Vec<Piece>,
    closed: Vec<Closed>,
    pub warnings: Vec<Warning>,
    /// Curves kept so far.
    pub curves: usize,
    vertices: usize,
    max_vertices: usize,
    duplicates: usize,
}

impl Collector {
    pub fn new(max_vertices: usize) -> Self {
        Collector {
            pieces: Vec::new(),
            closed: Vec::new(),
            warnings: Vec::new(),
            curves: 0,
            vertices: 0,
            max_vertices,
            duplicates: 0,
        }
    }

    /// Reserves `n` vertices; `Err(limit)` when the file needs more than the limit.
    pub fn count(&mut self, n: usize) -> Result<(), usize> {
        self.vertices = self.vertices.saturating_add(n);
        if self.vertices > self.max_vertices {
            return Err(self.max_vertices);
        }
        Ok(())
    }

    /// Adds a curve read from `line`; an open curve's last bulge is cleared.
    pub fn push(&mut self, mut vertices: Vec<Vertex>, closed: bool, line: usize) {
        if !closed && let Some(last) = vertices.last_mut() {
            last.bulge = 0.0;
        }
        self.duplicates += dedup(&mut vertices, closed);
        if vertices.len() < 2 {
            self.warnings.push(Warning {
                line: Some(line),
                message: "a curve of zero length is ignored".to_owned(),
            });
            return;
        }
        self.curves += 1;
        if closed {
            self.closed.push(Closed { vertices, line });
        } else {
            self.pieces.push(Piece { vertices, line });
        }
    }

    /// Chains the pieces; the warnings gathered so far come first.
    pub fn finish(mut self) -> Result<(Drawing, Vec<Warning>), ChainError> {
        if self.duplicates > 0 {
            self.warnings.push(Warning {
                line: None,
                message: format!("{} duplicate vertices merged", self.duplicates),
            });
        }
        let (drawing, chain) = assemble(self.pieces, self.closed)?;
        self.warnings.extend(chain);
        Ok((drawing, self.warnings))
    }
}

/// Collapses runs of vertices closer than [`MIN_SEGMENT`]; returns how many were removed. The
/// bulge kept is the one of the last vertex of a run (the segment leaving it).
pub(crate) fn dedup(vertices: &mut Vec<Vertex>, closed: bool) -> usize {
    let before = vertices.len();
    let mut out: Vec<Vertex> = Vec::with_capacity(before);
    for v in vertices.drain(..) {
        match out.last_mut() {
            Some(last) if (v.p - last.p).length() < MIN_SEGMENT => last.bulge = v.bulge,
            _ => out.push(v),
        }
    }
    if closed
        && out.len() > 1
        && let (Some(first), Some(last)) = (out.first().copied(), out.last().copied())
        && (last.p - first.p).length() < MIN_SEGMENT
    {
        out.pop();
    }
    *vertices = out;
    before - vertices.len()
}

/// Grid cell of a point; neighbouring cells hold every point within [`CHAIN_TOL`].
fn cell(p: Vec2) -> (i64, i64) {
    // Coordinates are bounded by the importers (|x| ≤ 1e6 mm), so these fit in i64.
    (
        (p.x / CHAIN_TOL).floor() as i64,
        (p.y / CHAIN_TOL).floor() as i64,
    )
}

/// Endpoint index: cell → (piece, is_end) in insertion order.
struct Ends {
    grid: BTreeMap<(i64, i64), Vec<(usize, bool)>>,
}

impl Ends {
    fn new(pieces: &[Piece]) -> Self {
        let mut grid: BTreeMap<(i64, i64), Vec<(usize, bool)>> = BTreeMap::new();
        for (i, p) in pieces.iter().enumerate() {
            if let (Some(a), Some(b)) = (p.vertices.first(), p.vertices.last()) {
                grid.entry(cell(a.p)).or_default().push((i, false));
                grid.entry(cell(b.p)).or_default().push((i, true));
            }
        }
        Ends { grid }
    }

    /// Unused piece ends within [`CHAIN_TOL`] of `p`, smallest piece index first.
    fn near(&self, p: Vec2, pieces: &[Piece], used: &[bool]) -> Vec<(usize, bool)> {
        let (cx, cy) = cell(p);
        let mut out = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = self
                    .grid
                    .get(&(cx.saturating_add(dx), cy.saturating_add(dy)))
                else {
                    continue;
                };
                for &(i, is_end) in list {
                    if used.get(i).copied().unwrap_or(true) {
                        continue;
                    }
                    let q = pieces.get(i).and_then(|pc| {
                        if is_end {
                            pc.vertices.last()
                        } else {
                            pc.vertices.first()
                        }
                    });
                    if q.is_some_and(|q| (q.p - p).length() <= CHAIN_TOL) {
                        out.push((i, is_end));
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }
}

/// `piece` reversed: the same curve from its last vertex to its first.
fn reverse(vertices: &[Vertex]) -> Vec<Vertex> {
    let n = vertices.len();
    (0..n)
        .rev()
        .filter_map(|k| {
            let v = vertices.get(k)?;
            let bulge = k
                .checked_sub(1)
                .and_then(|j| vertices.get(j))
                .map_or(0.0, |pv| -pv.bulge);
            Some(Vertex::arc(v.p, bulge))
        })
        .collect()
}

/// Joins pieces end to end into the longest chains it can, greedily in file order, and returns
/// the drawing plus warnings about branch points (three or more ends meeting).
fn assemble(
    pieces: Vec<Piece>,
    closed: Vec<Closed>,
) -> Result<(Drawing, Vec<Warning>), ChainError> {
    let mut warnings = Vec::new();
    let ends = Ends::new(&pieces);
    let mut used = vec![false; pieces.len()];
    // (line of first piece, closed, vertices); sorted by line below for file order.
    let mut out: Vec<(usize, bool, Vec<Vertex>)> = Vec::new();
    for c in closed {
        out.push((c.line, true, c.vertices));
    }
    for start in 0..pieces.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some(first) = pieces.get(start) else {
            continue;
        };
        if let Some(u) = used.get_mut(start) {
            *u = true;
        }
        let line = first.line;
        let mut chain = first.vertices.clone();
        // Forward from the end, then backward from the start.
        for forward in [true, false] {
            loop {
                let tip = if forward { chain.last() } else { chain.first() };
                let Some(tip) = tip.map(|v| v.p) else { break };
                let cands = ends.near(tip, &pieces, &used);
                let Some(&(i, is_end)) = cands.first() else {
                    break;
                };
                if cands.len() > 1 {
                    warnings.push(Warning {
                        line: Some(line),
                        message: format!(
                            "{} curve ends meet at {tip}; joined in file order",
                            cands.len() + 1
                        ),
                    });
                }
                if let Some(u) = used.get_mut(i) {
                    *u = true;
                }
                let Some(pc) = pieces.get(i) else { break };
                // Orient the piece so it continues the chain.
                let next = if forward == is_end {
                    reverse(&pc.vertices)
                } else {
                    pc.vertices.clone()
                };
                if forward {
                    // Drop the matched first vertex; the chain's tip keeps its position.
                    if let (Some(last), Some(head)) = (chain.last_mut(), next.first()) {
                        last.bulge = head.bulge;
                    }
                    chain.extend(next.into_iter().skip(1));
                } else {
                    // Drop the piece's copy of the tip; its new last vertex already carries the
                    // bulge of the segment into the tip.
                    let mut next = next;
                    next.pop();
                    next.extend(chain);
                    chain = next;
                }
            }
        }
        // A chain that returns to its start is a loop, unless it is a single line out and back
        // (two vertices without an arc enclose nothing); that stays an open curve.
        let returns = match (chain.first(), chain.last()) {
            (Some(a), Some(b)) => (a.p - b.p).length() <= CHAIN_TOL,
            _ => false,
        };
        let encloses = chain.len() > 3 || chain.iter().any(|v| v.bulge != 0.0);
        let is_loop = returns && chain.len() > 2 && encloses;
        if is_loop {
            chain.pop();
        }
        out.push((line, is_loop, chain));
    }
    out.sort_by_key(|o| o.0);
    let mut drawing = Drawing::default();
    for (line, closed, vertices) in out {
        let polyline =
            Polyline::new(vertices, closed).map_err(|error| ChainError { line, error })?;
        let curve = Curve { polyline, line };
        if closed {
            drawing.loops.push(curve);
        } else {
            drawing.curves.push(curve);
        }
    }
    Ok((drawing, warnings))
}
