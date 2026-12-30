//! Vertex and index data of the 3D view, ready to upload: built once per scene, independent of
//! the renderer, so it is tested without a GPU. Colours come from a palette indexed by a class
//! number in each line vertex; hiding a class changes only the palette mask, never the buffers.
//! A toolpath vertex also carries the slot of the operation that made its segment (the
//! preview's blocks, M2b.21), so showing one operation alone, the others hidden, is a mask in
//! the uniforms too ([`OpFocus`], [`shade`]).
//!
//! Zoomed out, a long toolpath has many segments per pixel. Coarser index lists (levels of
//! detail) then stand in for the full one: Douglas–Peucker simplification within runs of one
//! move class, so no point moves further than the level's tolerance and no colour changes, and
//! a level is drawn only while that tolerance is under half a pixel.
//!
//! Source: D. H. Douglas and T. K. Peucker, "Algorithms for the reduction of the number of
//! points required to represent a digitized line or its caricature", The Canadian
//! Cartographer 10(2), 1973.

use super::scene::Bounds;
use super::scene::Scene;
use pathcraft_engine::preview::ARC_FLAG;
use pathcraft_engine::preview::MoveClass;

/// Line classes beyond the move classes (`MoveClass::id` is 0…8).
pub const CLASS_DRAWING: u32 = 13;
pub const CLASS_STOCK: u32 = 14;
/// The rotary axis and its clearance cylinder (M6.16), shown with the stock.
pub const CLASS_ROTARY: u32 = 15;
/// Number of palette entries: the classes above, and from 16 on the playback's path, one per
/// move class (`playback::sim_class`).
pub const PALETTE_LEN: usize = 32;

/// Bytes of one line vertex: position (3 × f32) and its code (u32): the class number in the
/// low [`CLASS_BITS`] bits, the operation's slot above them ([`line_code`]).
pub const LINE_VERTEX_BYTES: usize = 16;
/// Bits of a line vertex's code that hold its class number.
pub const CLASS_BITS: u32 = 5;
/// Most operations a scene tells apart (far more than a setup has); the segments of any
/// further ones get no slot and are never hidden by [`OpFocus`].
pub const MAX_OP_SLOTS: usize = 1 << 16;

/// A line vertex's code: class number `class` and operation slot `slot` (0: no operation).
pub fn line_code(class: u32, slot: u32) -> u32 {
    (class & ((1 << CLASS_BITS) - 1)) | slot << CLASS_BITS
}

/// The class number and the operation slot of a line vertex's code.
pub fn split_code(code: u32) -> (u32, u32) {
    (code & ((1 << CLASS_BITS) - 1), code >> CLASS_BITS)
}

/// The operations a switched-off mask tells apart (M2d.4): the first [`OFF_SLOTS`] of a
/// toolpath; a switched-off operation after them stays drawn, and the view says so.
pub const OFF_SLOTS: usize = 1024;
/// The 32-bit words of that mask ([`OpFocus::off`]).
pub const OFF_WORDS: usize = OFF_SLOTS / 32;

/// How the toolpath's operations are shown (M2b.21): all of them, or one alone with the others
/// hidden, never dimmed (D62's review, the owner 2026-11-12); and those switched off in the job
/// tree hidden (M2d.4) until the setup is calculated again without them. A mask in the
/// uniforms; the buffers stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OpFocus {
    /// The slot in focus (an index into [`SceneBuffers::ops`] plus one); 0 shows all.
    pub slot: u32,
    /// The slots switched off: bit `n % 32` of word `n / 32` for slot `n + 1`.
    pub off: [u32; OFF_WORDS],
}

impl OpFocus {
    /// Marks slot `slot` switched off; false (and nothing marked) for slot 0 or one past
    /// [`OFF_SLOTS`].
    pub fn set_off(&mut self, slot: u32) -> bool {
        let Some(n) = slot.checked_sub(1) else {
            return false;
        };
        match self.off.get_mut((n / 32) as usize) {
            Some(w) => {
                *w |= 1 << (n % 32);
                true
            }
            None => false,
        }
    }

    /// Whether slot `slot` is switched off.
    pub fn is_off(&self, slot: u32) -> bool {
        slot.checked_sub(1).is_some_and(|n| {
            self.off
                .get((n / 32) as usize)
                .is_some_and(|w| w >> (n % 32) & 1 == 1)
        })
    }
}

/// What the line shader does with a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shade {
    Full,
    Hidden,
}

/// The line shader's rule (`fs_line` in `view3d.wgsl`), for a segment whose first vertex has
/// `code`: hidden when its class is not in `visible`, or its operation is switched off (M2d.4);
/// with an operation in focus, a segment of another operation is hidden. Lines of no operation
/// (drawings, stock, the playback path) are never hidden by the focus.
pub fn shade(code: u32, visible: u32, focus: OpFocus) -> Shade {
    let (class, slot) = split_code(code);
    if visible >> class & 1 == 0 || focus.is_off(slot) {
        return Shade::Hidden;
    }
    if focus.slot == 0 || slot == 0 || slot == focus.slot {
        Shade::Full
    } else {
        Shade::Hidden
    }
}

/// The classes drawn dashed: rapids, of the preview and of the playback (M2b.21; not by colour
/// alone, review K3).
pub fn dashed_mask() -> u32 {
    1 << MoveClass::Rapid.id() | 1 << super::playback::sim_class(MoveClass::Rapid)
}

/// The dash pattern of a dashed line, in points: its period and the part of it drawn.
pub const DASH_PERIOD: f32 = 9.0;
pub const DASH_ON: f32 = 0.6;

/// One operation of the toolpath: its id and how many segments it made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpSegments {
    pub op: String,
    pub segments: usize,
}
/// Bytes of one mesh vertex: position and normal (6 × f32).
pub const MESH_VERTEX_BYTES: usize = 24;

/// The colour of a move class, sRGB with alpha, on the dark background (§9.1: dark theme only).
/// Rapids warm and bright so they are never missed; cutting a calm blue; entries and exits
/// green; links violet.
pub fn class_color(c: MoveClass) -> [f32; 4] {
    match c {
        MoveClass::Rapid => [1.0, 0.33, 0.27, 1.0],
        MoveClass::Cut => [0.30, 0.66, 1.0, 1.0],
        MoveClass::Plunge => [1.0, 0.85, 0.20, 1.0],
        MoveClass::Ramp => [1.0, 0.60, 0.15, 1.0],
        MoveClass::LeadIn => [0.35, 0.85, 0.40, 1.0],
        MoveClass::LeadOut => [0.20, 0.72, 0.62, 1.0],
        MoveClass::Link => [0.72, 0.52, 1.0, 1.0],
        MoveClass::Drill => [1.0, 0.42, 0.80, 1.0],
        MoveClass::Reorient => [0.95, 0.95, 0.95, 1.0],
    }
}

/// The colour of the solid parts (shaded in the shader).
pub const PART_COLOR: [f32; 4] = [0.62, 0.66, 0.72, 1.0];
/// How strongly the selected part's body is tinted with the accent, and the hovered part's
/// (lighter), M2g.6; and how strongly the selected operation's toolpath is.
pub const SELECTED_TINT: f32 = 0.45;
pub const HOVERED_TINT: f32 = 0.2;
pub const SELECTED_PATH_TINT: f32 = 0.55;
/// The view's background.
pub const BACKGROUND: [f32; 4] = [0.08, 0.085, 0.095, 1.0];

/// The full palette by class number.
pub fn palette() -> [[f32; 4]; PALETTE_LEN] {
    let mut p = [[0.5, 0.5, 0.5, 1.0]; PALETTE_LEN];
    for c in MoveClass::ALL {
        if let Some(e) = p.get_mut(usize::from(c.id())) {
            *e = class_color(c);
        }
        if let Some(e) = p.get_mut(super::playback::sim_class(c) as usize) {
            *e = class_color(c);
        }
    }
    if let Some(e) = p.get_mut(CLASS_DRAWING as usize) {
        *e = [0.85, 0.85, 0.80, 1.0];
    }
    if let Some(e) = p.get_mut(CLASS_STOCK as usize) {
        *e = [0.80, 0.68, 0.45, 1.0];
    }
    if let Some(e) = p.get_mut(CLASS_ROTARY as usize) {
        *e = [0.45, 0.70, 0.85, 1.0];
    }
    p
}

/// Which line classes are drawn: bit `n` for class `n`.
pub fn visible_mask(hidden: &[MoveClass], show_stock: bool, show_drawings: bool) -> u32 {
    let mut mask = 0u32;
    for c in MoveClass::ALL {
        if !hidden.contains(&c) {
            mask |= 1 << c.id();
        }
    }
    if show_stock {
        mask |= 1 << CLASS_STOCK | 1 << CLASS_ROTARY;
    }
    if show_drawings {
        mask |= 1 << CLASS_DRAWING;
    }
    mask
}

/// The scene as GPU-ready bytes. Positions are relative to `origin` (the scene's centre), so
/// `f32` keeps sub-micron precision wherever the part sits.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneBuffers {
    pub origin: [f64; 3],
    pub bounds: Bounds,
    /// Triangle list, [`MESH_VERTEX_BYTES`] per vertex, flat face normals.
    pub mesh: Vec<u8>,
    pub mesh_vertices: u32,
    /// Each solid's run of vertices in `mesh`, in scene order: the shader tints the selected
    /// and the hovered part's run (M2g.6).
    pub solids: Vec<SolidRange>,
    /// Line vertices, [`LINE_VERTEX_BYTES`] each: the toolpath chain first, then drawings and
    /// stock edges.
    pub lines: Vec<u8>,
    pub line_vertices: u32,
    /// `u32` index pairs into `lines`, one pair per segment.
    pub line_indices: Vec<u8>,
    pub line_index_count: u32,
    /// Toolpath segments per class number.
    pub segments_by_class: [u64; PALETTE_LEN],
    /// The toolpath's operations in the order they first appear; slot `i + 1` is `ops[i]`.
    pub ops: Vec<OpSegments>,
    /// Coarser index lists, coarsest first; each ends with the same drawing and stock pairs.
    pub lods: Vec<Lod>,
    /// What each part takes of the buffers, solids first (M2g.2: a part hidden with the eye on
    /// its row is left out of the draw calls, [`SceneBuffers::draw_ranges`]).
    pub parts: Vec<PartRanges>,
    /// The drawing and stock indices that end every index list.
    pub tail_indices: u32,
}

/// What one part takes of the buffers (M2g.2): a solid's run of mesh vertices, or a drawing's
/// run of line indices counted from the start of the drawing and stock pairs that end every
/// index list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRanges {
    pub id: String,
    /// Mesh vertices (a solid's; empty for a drawing).
    pub mesh: std::ops::Range<u32>,
    /// Line indices after the toolpath's (a drawing's; empty for a solid).
    pub lines: std::ops::Range<u32>,
}

/// What a frame draws of the scene's buffers (M2g.2): the runs of mesh vertices and of line
/// indices of index list `list`, without the parts hidden; the dimmed parts' runs apart
/// (M2l.17), drawn dimmed towards the background.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DrawRanges {
    pub mesh: Vec<std::ops::Range<u32>>,
    pub lines: Vec<std::ops::Range<u32>>,
    pub dim_mesh: Vec<std::ops::Range<u32>>,
    pub dim_lines: Vec<std::ops::Range<u32>>,
}

/// A solid's vertices in [`SceneBuffers::mesh`]: `start..end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolidRange {
    pub id: String,
    pub start: u32,
    pub end: u32,
}

/// A level of detail: the toolpath's index pairs, simplified within `tolerance` mm.
#[derive(Debug, Clone, PartialEq)]
pub struct Lod {
    pub tolerance: f64,
    pub indices: Vec<u8>,
    pub count: u32,
}

/// Toolpaths shorter than this are always drawn in full.
pub const LOD_MIN_SEGMENTS: usize = 50_000;
/// The levels' tolerances as fractions of the scene's radius (a pixel is about radius / 360
/// at fit-to-part in an 800-pixel-high view).
const LOD_FRACTIONS: [f64; 3] = [1.0 / 800.0, 1.0 / 3200.0, 1.0 / 12800.0];
/// Longest run simplified as one piece; bounds Douglas–Peucker's worst case.
const LOD_CHUNK: usize = 256;

impl SceneBuffers {
    /// The vertex run of the solid `id` as the shader's range (`[start, end)`); `[0, 0]`, which
    /// holds no vertex, when there is none.
    pub fn solid_range(&self, id: Option<&str>) -> [u32; 2] {
        id.and_then(|id| self.solids.iter().find(|s| s.id == id))
            .map_or([0, 0], |s| [s.start, s.end])
    }

    /// The level to draw when a pixel is `pixel_mm` wide: the coarsest whose tolerance is at
    /// most half a pixel; `None` for the full detail.
    pub fn pick_lod(&self, pixel_mm: f64) -> Option<usize> {
        if !(pixel_mm.is_finite() && pixel_mm > 0.0) {
            return None;
        }
        self.lods.iter().position(|l| l.tolerance <= pixel_mm / 2.0)
    }

    /// The runs to draw of index list `list` (0 the full one, `n + 1` level `n`) with the
    /// parts `hidden` left out (M2g.2) and the parts `dimmed` apart (M2l.17): the whole mesh
    /// and list when none is, else the runs between those parts', and the dimmed parts' own
    /// runs (a part both hidden and dimmed is hidden). An unknown list draws no lines.
    pub fn draw_ranges(&self, list: usize, hidden: &[String], dimmed: &[String]) -> DrawRanges {
        let count = match list {
            0 => self.line_index_count,
            n => self.lods.get(n - 1).map_or(0, |l| l.count),
        };
        // The drawing and stock pairs end every list: they start `tail` indices before its end.
        let start = count.saturating_sub(self.tail_indices);
        let lines_of =
            |p: &PartRanges| p.lines.start.saturating_add(start)..p.lines.end.saturating_add(start);
        let apart: Vec<&PartRanges> = self
            .parts
            .iter()
            .filter(|p| hidden.contains(&p.id) || dimmed.contains(&p.id))
            .collect();
        let dim: Vec<&PartRanges> = apart
            .iter()
            .copied()
            .filter(|p| !hidden.contains(&p.id))
            .collect();
        let mesh = apart.iter().map(|p| p.mesh.clone()).collect();
        let lines = apart.iter().map(|p| lines_of(p)).collect();
        let nonempty = |r: &std::ops::Range<u32>| !r.is_empty();
        DrawRanges {
            mesh: runs_between(0..self.mesh_vertices, mesh),
            lines: runs_between(0..count, lines),
            dim_mesh: dim
                .iter()
                .map(|p| p.mesh.clone())
                .filter(nonempty)
                .collect(),
            dim_lines: dim.iter().map(|p| lines_of(p)).filter(nonempty).collect(),
        }
    }
}

/// The runs of `whole` outside `holes`, in order; none empty.
fn runs_between(
    whole: std::ops::Range<u32>,
    mut holes: Vec<std::ops::Range<u32>>,
) -> Vec<std::ops::Range<u32>> {
    holes.retain(|h| !h.is_empty());
    holes.sort_by_key(|h| h.start);
    let mut runs = Vec::new();
    let mut at = whole.start;
    for h in holes {
        let end = h.start.min(whole.end);
        if end > at {
            runs.push(at..end);
        }
        at = at.max(h.end);
    }
    if at < whole.end {
        runs.push(at..whole.end);
    }
    runs
}

fn dist2_to_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [0, 1, 2].map(|k| b[k] - a[k]);
    let ap = [0, 1, 2].map(|k| p[k] - a[k]);
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = [0, 1, 2].map(|k| ap[k] - ab[k] * t);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// Index pairs of the chain `points` (segment `i` from point `i` to `i + 1`, vertex code
/// `codes[i]`: class and operation), simplified within `tol` inside runs of one code;
/// returns the number of indices written.
fn simplify(points: &[[f64; 3]], codes: &[u32], tol: f64, out: &mut Vec<u8>) -> usize {
    let tol2 = tol * tol;
    let mut written = 0;
    let mut emit = |a: usize, b: usize| {
        out.extend_from_slice(&(a as u32).to_le_bytes());
        out.extend_from_slice(&(b as u32).to_le_bytes());
        written += 2;
    };
    let class = |i: usize| codes.get(i).copied();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < codes.len() {
        let c = class(i);
        let mut j = i + 1;
        while j < codes.len() && j - i < LOD_CHUNK && class(j) == c {
            j += 1;
        }
        // Segments i..j, points i..=j.
        stack.push((i, j));
        while let Some((a, b)) = stack.pop() {
            let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) else {
                continue;
            };
            let mut far = (0.0, a);
            for k in a + 1..b {
                if let Some(&p) = points.get(k) {
                    let d = dist2_to_segment(p, pa, pb);
                    if d > far.0 {
                        far = (d, k);
                    }
                }
            }
            if far.0 > tol2 {
                stack.push((far.1, b));
                stack.push((a, far.1));
            } else {
                emit(a, b);
            }
        }
        i = j;
    }
    written
}

fn push_line_vertex(out: &mut Vec<u8>, p: [f64; 3], class: u32) {
    for v in p {
        out.extend_from_slice(&(v as f32).to_le_bytes());
    }
    out.extend_from_slice(&class.to_le_bytes());
}

fn rel(p: [f32; 3], o: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| f64::from(p[i]) - o[i])
}

/// The class number a line vertex carries for a segment's class byte.
fn line_class(b: u8) -> u32 {
    u32::from(b & !ARC_FLAG)
}

/// Builds the buffers. Fails when the scene is empty or a count does not fit the GPU's `u32`
/// indices; the counts it can reach are capped by [`Scene::from_value`].
pub fn build(scene: &Scene) -> Result<SceneBuffers, String> {
    let bounds = scene
        .bounds()
        .ok_or_else(|| "the scene is empty".to_owned())?;
    let origin = bounds.center();
    let too_many = |what: &str| format!("too many {what} for the GPU's 32-bit indices");

    // Solids: flat-shaded triangle list.
    let tri_count: usize = scene.solids.iter().map(|s| s.triangles.len()).sum();
    let mesh_vertices = tri_count
        .checked_mul(3)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| too_many("triangles"))?;
    let mut mesh = Vec::with_capacity(tri_count.saturating_mul(3 * MESH_VERTEX_BYTES));
    let mut solids = Vec::with_capacity(scene.solids.len());
    let mut parts = Vec::with_capacity(scene.solids.len() + scene.drawings.len());
    let mut first: u32 = 0;
    for s in &scene.solids {
        // Within `mesh_vertices`, which fits a u32.
        let end = first.saturating_add(u32::try_from(s.triangles.len() * 3).unwrap_or(u32::MAX));
        parts.push(PartRanges {
            id: s.id.clone(),
            mesh: first..end,
            lines: 0..0,
        });
        solids.push(SolidRange {
            id: s.id.clone(),
            start: first,
            end,
        });
        first = end;
        for t in &s.triangles {
            let v = t.map(|i| {
                s.vertices
                    .get(i as usize)
                    .map(|&p| rel(p, origin))
                    .unwrap_or([0.0; 3])
            });
            let e1 = [0, 1, 2].map(|k| v[1][k] - v[0][k]);
            let e2 = [0, 1, 2].map(|k| v[2][k] - v[0][k]);
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let n = if len > 0.0 {
                n.map(|x| x / len)
            } else {
                [0.0, 0.0, 1.0]
            };
            for p in v {
                for x in p.into_iter().chain(n) {
                    mesh.extend_from_slice(&(x as f32).to_le_bytes());
                }
            }
        }
    }

    // Lines: the toolpath chain (each vertex carries the class of the segment it starts, and
    // the shader takes the class from a segment's first vertex), then drawings and stock.
    let path_points = scene.toolpath.as_ref().map_or(0, |t| t.points.len());
    let path_segments = scene.toolpath.as_ref().map_or(0, |t| t.segments());
    let drawing_lines: usize = scene.drawings.iter().map(|d| d.lines.len()).sum();
    let rotary = scene.rotary_lines();
    let wrapped = scene.wrapped_lines().count();
    let stock_lines = if scene.stock.is_some() { 12 } else { 0 } + rotary.len() + wrapped;
    let line_vertex_count = path_points
        .checked_add(drawing_lines.saturating_mul(2))
        .and_then(|n| n.checked_add(stock_lines * 2))
        .ok_or_else(|| too_many("lines"))?;
    let line_vertices = u32::try_from(line_vertex_count).map_err(|_| too_many("lines"))?;
    let index_count = path_segments
        .checked_add(drawing_lines)
        .and_then(|n| n.checked_add(stock_lines))
        .and_then(|n| n.checked_mul(2))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| too_many("lines"))?;
    let mut lines = Vec::with_capacity(line_vertex_count.saturating_mul(LINE_VERTEX_BYTES));
    let mut idx = Vec::with_capacity((index_count as usize).saturating_mul(4));
    let mut segments_by_class = [0u64; PALETTE_LEN];
    let mut next: u32 = 0;
    let mut path_tips: Vec<[f64; 3]> = Vec::new();
    let mut ops: Vec<OpSegments> = Vec::new();
    // Each segment's vertex code: its class and its operation's slot.
    let mut codes: Vec<u32> = Vec::new();
    let pair = |idx: &mut Vec<u8>, a: u32, b: u32| {
        idx.extend_from_slice(&a.to_le_bytes());
        idx.extend_from_slice(&b.to_le_bytes());
    };
    if let Some(t) = &scene.toolpath {
        codes = op_codes(t, &mut ops);
        let last = codes.last().copied().unwrap_or(0);
        if t.segments() >= LOD_MIN_SEGMENTS {
            path_tips.reserve(t.points.len());
        }
        for (i, p) in t.points.iter().enumerate() {
            let code = codes.get(i).copied().unwrap_or(last);
            let q = rel(p.tip, origin);
            push_line_vertex(&mut lines, q, code);
            if t.segments() >= LOD_MIN_SEGMENTS {
                path_tips.push(q);
            }
        }
        for (i, &b) in t.classes.iter().enumerate() {
            let i = i as u32;
            pair(&mut idx, i, i + 1);
            if let Some(n) = segments_by_class.get_mut(line_class(b) as usize) {
                *n += 1;
            }
        }
        next = t.points.len() as u32;
    }
    let mut at: u32 = 0;
    for d in &scene.drawings {
        // Within `index_count`, which fits.
        let end = at.saturating_add(u32::try_from(d.lines.len() * 2).unwrap_or(u32::MAX));
        parts.push(PartRanges {
            id: d.id.clone(),
            mesh: 0..0,
            lines: at..end,
        });
        at = end;
        for [a, b] in &d.lines {
            push_line_vertex(&mut lines, rel(*a, origin), CLASS_DRAWING);
            push_line_vertex(&mut lines, rel(*b, origin), CLASS_DRAWING);
            pair(&mut idx, next, next + 1);
            next += 2;
        }
    }
    if let Some(s) = &scene.stock {
        let corner = |i: usize| -> [f64; 3] {
            [0, 1, 2].map(|k| {
                let v = if i >> k & 1 == 1 { s.max[k] } else { s.min[k] };
                v - origin[k]
            })
        };
        // The 12 edges of the box: corners that differ in one coordinate.
        for a in 0..8usize {
            for k in 0..3 {
                let b = a | (1 << k);
                if b != a {
                    push_line_vertex(&mut lines, corner(a), CLASS_STOCK);
                    push_line_vertex(&mut lines, corner(b), CLASS_STOCK);
                    pair(&mut idx, next, next + 1);
                    next += 2;
                }
            }
        }
    }
    // The rotary axis and its clearance cylinder (M6.16), counted with the stock's lines.
    for [a, b] in &rotary {
        let shift = |p: [f64; 3]| [0, 1, 2].map(|k| p[k] - origin[k]);
        push_line_vertex(&mut lines, shift(*a), CLASS_ROTARY);
        push_line_vertex(&mut lines, shift(*b), CLASS_ROTARY);
        pair(&mut idx, next, next + 1);
        next += 2;
    }
    // A wrapped operation's drawing as the engine lays it on its cylinder (M7.17), drawn as a
    // drawing and counted with the stock's lines: it is no part, so nothing picks it.
    for [a, b] in scene.wrapped_lines() {
        push_line_vertex(&mut lines, rel(*a, origin), CLASS_DRAWING);
        push_line_vertex(&mut lines, rel(*b, origin), CLASS_DRAWING);
        pair(&mut idx, next, next + 1);
        next += 2;
    }
    // The levels of detail: simplified toolpath pairs, then the same drawing and stock pairs.
    let mut lods = Vec::new();
    if !path_tips.is_empty() {
        let tail = idx.get(path_segments * 8..).unwrap_or(&[]);
        for f in LOD_FRACTIONS {
            let tolerance = bounds.radius() * f;
            let mut indices = Vec::new();
            let n = simplify(&path_tips, &codes, tolerance, &mut indices);
            // A level that saves little is not worth its memory.
            if n * 10 > path_segments * 2 * 7 {
                continue;
            }
            indices.extend_from_slice(tail);
            let count = u32::try_from(indices.len() / 4).map_err(|_| too_many("lines"))?;
            lods.push(Lod {
                tolerance,
                indices,
                count,
            });
        }
    }
    Ok(SceneBuffers {
        origin,
        bounds,
        mesh,
        mesh_vertices,
        solids,
        lines,
        line_vertices,
        line_indices: idx,
        line_index_count: index_count,
        segments_by_class,
        ops,
        lods,
        parts,
        tail_indices: u32::try_from((drawing_lines + stock_lines) * 2)
            .map_err(|_| too_many("lines"))?,
    })
}

/// The vertex code of each segment of `t` (its class and its operation's slot, from the
/// preview's blocks), and the operations by slot with their segment counts in `ops`. A segment
/// no block holds, or past [`MAX_OP_SLOTS`] operations, has slot 0.
fn op_codes(t: &super::scene::Toolpath, ops: &mut Vec<OpSegments>) -> Vec<u32> {
    let mut slots = vec![0u32; t.segments()];
    let mut by_id: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for b in &t.blocks {
        let slot = match by_id.get(b.op.as_str()) {
            Some(&s) => s,
            None if ops.len() < MAX_OP_SLOTS => {
                ops.push(OpSegments {
                    op: b.op.clone(),
                    segments: 0,
                });
                by_id.insert(&b.op, ops.len());
                ops.len()
            }
            None => continue,
        };
        let end = b.first.saturating_add(b.count).min(slots.len());
        let Some(range) = slots.get_mut(b.first.min(end)..end) else {
            continue;
        };
        for s in range.iter_mut() {
            *s = slot as u32;
        }
        if let Some(o) = ops.get_mut(slot - 1) {
            o.segments = o.segments.saturating_add(range.len());
        }
    }
    t.classes
        .iter()
        .zip(slots)
        .map(|(&b, slot)| line_code(line_class(b), slot))
        .collect()
}
