//! The verification part of a setup cut from 2D drawings (D30): the stock minus what each
//! operation removes down to its bottom, as a closed, edge-manifold mesh in the workpiece frame.
//!
//! Source: no published algorithm beyond its parts. The removal sets are polygons (arcs within
//! `LINEAR_TOL`, on the side away from the removal, so a removal polygon holds its true set).
//! `geom::arrange` splits the stock rectangle by all of them into faces (de Berg et al.,
//! "Computational Geometry", §2.3); each face is left at the lowest bottom
//! of the operations whose set holds a point inside it, or at the stock top; faces become top and
//! bottom triangles (`geom::triangulate`, ear clipping), and each edge between faces left at
//! different heights a vertical wall. A wall's vertical sides are split at every height that
//! meets that vertex, so every mesh edge is shared by exactly two triangles (the oracle's
//! closed-mesh rule, oracle.md §1); the result is checked for that before use.
//!
//! The strategies are not consulted: what an operation removes comes from its kind, selection,
//! side and bottom alone. That reading of `side` is shared with the profile strategy, which is
//! why a supplied `verify_part` takes precedence (architecture §3).

use std::collections::BTreeMap;

use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::arrange;
use pathcraft_geom::triangulate;
use pathcraft_mesh::Mesh;

/// How far (mm) the polygons replacing arcs may stray from them, always away from the removed
/// side: well inside the oracle's tolerances. Finer polygons put fewer grid cells in the band
/// between the drawn and the derived wall (one-cell leftover warnings) but make verification
/// slower (more wall triangles near every move); 0.001 mm balances the two on the corpus.
pub const LINEAR_TOL: f64 = 1e-3;
/// Tile size (mm) of the stock, and the most tiles.
const TILE: f64 = 5.0;
const MAX_TILES: usize = 4096;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_POINTS_PER_CURVE: usize = 200_000;
pub const MAX_SEGMENTS: usize = 1_000_000;

/// The material one operation removes, in the workpiece frame's XY plane.
#[derive(Debug, Clone, PartialEq)]
pub enum Removal {
    /// Inside the rings (even-odd).
    Inside(Vec<Vec<Vec2>>),
    /// Outside the rings (even-odd).
    Outside(Vec<Vec<Vec2>>),
    /// The whole stock.
    Everywhere,
    /// A V-carving of the regions the rings bound (M5.37): sloped walls, not a flat bottom.
    /// `Cut::bottom` is the operation's `heights.bottom`, or −∞ without one; the carving's own
    /// floor comes from the stock top ([`Carve::floor`]).
    Carve(Carve),
    /// Inside the rings (even-odd), at least `allowance` from them: a pocket that clears for a
    /// V-carving on the same curves, its `heights.allowance_xy` keeping it off the carving's
    /// walls (crates/job's `Vcarve`, flat-bottom mode). A carving with the same rings must be
    /// among the cuts: the inset is measured with its distance field.
    Inset {
        rings: Vec<Vec<Vec2>>,
        allowance: f64,
    },
}

/// What a `vcarve` asks for, read from the job (crates/job's `Vcarve`).
#[derive(Debug, Clone, PartialEq)]
pub struct Carve {
    /// The regions' boundaries (even-odd), arcs as polygons outside the regions.
    pub rings: Vec<Vec<Vec2>>,
    /// Depth per mm of distance from the outline: 1 / tan(angle / 2).
    pub depth_per_mm: f64,
    /// How far below the stock top the walls meet the outline (M5.38's `start_depth`; 0 until
    /// the job has it). The cone cuts above it, outside the outline.
    pub start_depth: f64,
    /// The bit's cutting depth below the stock top: its cone's height, at most its flute
    /// length.
    pub cutting_depth: f64,
    /// `heights.bottom`: the depth limit, or in flat-bottom mode the floor.
    pub bottom: Option<f64>,
    pub flat_bottom: bool,
    /// `heights.top`, which must be the stock top.
    pub top: Option<f64>,
}

impl Carve {
    /// The height of the carving's floor for the stock top `top`: the bit's cutting depth and
    /// `heights.bottom`, whichever is higher; in flat-bottom mode `heights.bottom`, which may
    /// not lie below the cutting depth. Errors in words.
    pub fn floor(&self, top: f64) -> Result<f64, String> {
        if let Some(t) = self.top
            && (t - top).abs() > 1e-9
        {
            return Err(format!(
                "a V-carving starts at the stock top ({top}), not at heights.top {t}"
            ));
        }
        let reach = top - self.cutting_depth;
        let floor = match (self.flat_bottom, self.bottom) {
            (true, None) => return Err("flat-bottom mode needs heights.bottom".to_owned()),
            (true, Some(b)) if b < reach - 1e-9 => {
                return Err(format!(
                    "the flat floor at {b} lies below the bit's cutting depth ({reach})"
                ));
            }
            (true, Some(b)) => b,
            (false, b) => b.map_or(reach, |b| b.max(reach)),
        };
        if floor > top - self.start_depth + 1e-9 {
            return Err(format!(
                "the carving's floor at {floor} lies above its start depth ({})",
                top - self.start_depth
            ));
        }
        Ok(floor)
    }
}

/// One operation's removal and the height it leaves (`bottom`, workpiece frame).
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub removal: Removal,
    pub bottom: f64,
    /// The part the operation works on (`None`: no particular part, such as facing the whole
    /// stock). On a nested sheet another part's standing outline stops it ([`Standing`]).
    pub part: Option<String>,
}

/// The outline of every instance of one part on a nested sheet (issue #305): material that no
/// other part's operation may remove. Rings in the workpiece frame's XY plane, even-odd, each
/// holding the instance's true outline (arcs as polygons outside it).
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub part: String,
    pub rings: Vec<Vec<Vec2>>,
}

pub(crate) fn even_odd(rings: &[Vec<Vec2>], p: Vec2) -> bool {
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (Some(a), Some(b)) = (ring.get(i), ring.get((i + 1) % n)) else {
                continue;
            };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

impl Cut {
    /// Whether this cut lowers the point `p`, with `standing` the outlines of the instances
    /// on a nested sheet: a cut of one part never removes another part's standing material.
    /// A cut of no particular part (facing) is not stopped.
    fn lowers(&self, p: Vec2, standing: &[Standing]) -> bool {
        self.removes(p)
            && !standing.iter().any(|s| {
                self.part.as_ref().is_some_and(|own| *own != s.part) && even_odd(&s.rings, p)
            })
    }

    /// Whether another part's standing outline holds `p` against this cut (issue #305).
    pub(crate) fn stopped(&self, p: Vec2, standing: &[Standing]) -> bool {
        standing
            .iter()
            .any(|s| self.part.as_ref().is_some_and(|own| *own != s.part) && even_odd(&s.rings, p))
    }

    fn removes(&self, p: Vec2) -> bool {
        match &self.removal {
            Removal::Inside(r) => even_odd(r, p),
            Removal::Outside(r) => !even_odd(r, p),
            Removal::Everywhere => true,
            // Sloped: the terrain path takes them (`carve_cells`).
            Removal::Carve(_) | Removal::Inset { .. } => false,
        }
    }
}

/// Polygons that together hold the band of radius `r` around the polyline through `pts`
/// (closed back to its first point when `closed`): what a tool of radius `r` removes with its
/// centre on the curve. A rectangle per segment, a circular sector on the outside of every
/// turn, and half discs at the ends of an open curve. Every polygon is circumscribed (it holds
/// its exact shape), so their union holds the band; each is a separate removal.
pub fn band(pts: &[Vec2], closed: bool, r: f64) -> Vec<Vec<Vec2>> {
    use pathcraft_geom::m;
    let mut out = Vec::new();
    if !(r.is_finite() && r > 0.0) {
        return out;
    }
    // Distinct consecutive points.
    let mut p: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &q in pts {
        if p.last().is_none_or(|l: &Vec2| (*l - q).length() > 1e-9) {
            p.push(q);
        }
    }
    if closed
        && p.len() > 1
        && p.first()
            .zip(p.last())
            .is_some_and(|(a, b)| (*a - *b).length() <= 1e-9)
    {
        p.pop();
    }
    let n = p.len();
    if n == 0 {
        return out;
    }
    // Largest angle per edge of a polygon around an arc of radius r that stays within the
    // chord tolerance outside it.
    let max_step = 2.0 * m::acos(r / (r + LINEAR_TOL));
    let sector = |c: Vec2, a0: f64, sweep: f64| -> Vec<Vec2> {
        let k = ((sweep / max_step).ceil() as usize).clamp(1, 4096);
        let d = sweep / k as f64;
        let big = r / m::cos(d / 2.0);
        let mut ring = vec![c];
        for i in 0..=k {
            let a = a0 + d * i as f64;
            ring.push(c + Vec2::new(m::cos(a), m::sin(a)) * big);
        }
        ring
    };
    if n == 1 {
        // A lone point: the whole disc, without the centre and the repeated end.
        if let Some(&c) = p.first() {
            let mut ring = sector(c, 0.0, 2.0 * m::PI);
            ring.remove(0);
            ring.pop();
            out.push(ring);
        }
        return out;
    }
    let segs = if closed { n } else { n - 1 };
    let dir = |i: usize| -> Vec2 {
        let a = p.get(i % n).copied().unwrap_or_default();
        let b = p.get((i + 1) % n).copied().unwrap_or_default();
        let d = b - a;
        d * (1.0 / d.length())
    };
    for i in 0..segs {
        let a = p.get(i % n).copied().unwrap_or_default();
        let b = p.get((i + 1) % n).copied().unwrap_or_default();
        let nl = dir(i).perp() * r;
        out.push(vec![a - nl, b - nl, b + nl, a + nl]);
    }
    let angle = |v: Vec2| m::atan2(v.y, v.x);
    // Joints: the sector between the two segments' normals on the outside of the turn.
    let joints: Vec<usize> = if closed {
        (0..n).collect()
    } else {
        (1..n - 1).collect()
    };
    for j in joints {
        let (din, dout) = (dir((j + n - 1) % n), dir(j));
        let (cross, dot) = (din.cross(dout), din.dot(dout));
        let turn = m::atan2(cross.abs(), dot);
        if turn <= 1e-12 {
            continue;
        }
        let c = p.get(j).copied().unwrap_or_default();
        let a0 = if cross > 0.0 {
            angle(-din.perp()) // turning left: the gap is on the right
        } else {
            angle(dout.perp())
        };
        out.push(sector(c, a0, turn));
    }
    if !closed {
        let (Some(&a), Some(&b)) = (p.first(), p.last()) else {
            return out;
        };
        out.push(sector(a, angle(dir(0).perp()), m::PI));
        out.push(sector(b, angle(-dir(n - 2).perp()), m::PI));
    }
    out
}

/// A vertex where faces left at different heights touch at a point: its out-going edges in
/// angular order, and per height the sheet of every sector (sector i lies counter-clockwise
/// after edge i). Sectors joined by material just below or just above a height share a sheet;
/// each sheet gets its own copy of the vertex at that height, so that every vertical edge there
/// belongs to exactly two walls.
struct Pinch {
    angles: Vec<f64>,
    targets: Vec<u32>,
    sheets: BTreeMap<u64, Vec<u32>>,
}

impl Pinch {
    /// The sector holding direction `angle` (radians).
    fn sector_of(&self, angle: f64) -> usize {
        let n = self.angles.len();
        self.angles
            .iter()
            .rposition(|&a| a <= angle)
            .unwrap_or(n.saturating_sub(1))
    }

    /// The sector left of the edge to `w`.
    fn left_of(&self, w: u32) -> usize {
        self.targets.iter().position(|&t| t == w).unwrap_or(0)
    }

    /// The sector right of the edge to `w`.
    fn right_of(&self, w: u32) -> usize {
        let n = self.targets.len().max(1);
        (self.left_of(w) + n - 1) % n
    }
}

/// The pinches of the arrangement, by vertex. `height` gives a face's height (`None`: the
/// unbounded face); `at` the heights meeting at each vertex.
fn pinches(
    arr: &pathcraft_geom::Arrangement,
    at: &[Vec<f64>],
    height: &dyn Fn(Option<u32>) -> f64,
) -> BTreeMap<u32, Pinch> {
    let pts = &arr.vertices;
    let pos = |v: u32| pts.get(v as usize).copied().unwrap_or_default();
    // Out-going edges of every vertex: (angle, other end, face on the left).
    let mut out: Vec<Vec<(f64, u32, Option<u32>)>> = vec![Vec::new(); pts.len()];
    for e in &arr.edges {
        for (from, to, left) in [(e.a, e.b, e.left), (e.b, e.a, e.right)] {
            let d = pos(to) - pos(from);
            if let Some(list) = out.get_mut(from as usize) {
                list.push((pathcraft_geom::m::atan2(d.y, d.x), to, left));
            }
        }
    }
    let mut result = BTreeMap::new();
    for (v, list) in out.iter_mut().enumerate() {
        if list.len() < 4 {
            continue;
        }
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = list.len();
        let h: Vec<f64> = list.iter().map(|e| height(e.2)).collect();
        let Some(levels) = at.get(v) else { continue };
        let solid_at = |t: f64| -> Vec<bool> { h.iter().map(|&x| x > t).collect() };
        let runs = |m: &[bool]| {
            let starts = (0..n)
                .filter(|&i| m.get(i) == Some(&true) && m.get((i + n - 1) % n) == Some(&false))
                .count();
            if starts == 0 && m.iter().all(|&x| x) {
                1
            } else {
                starts
            }
        };
        let mids: Vec<f64> = levels.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect();
        if !mids.iter().any(|&t| runs(&solid_at(t)) > 1) {
            continue;
        }
        let mut sheets = BTreeMap::new();
        for (k, &z) in levels.iter().enumerate() {
            let mut parent: Vec<usize> = (0..n).collect();
            fn root(p: &mut [usize], mut i: usize) -> usize {
                for _ in 0..p.len() {
                    let Some(&q) = p.get(i) else { break };
                    if q == i {
                        break;
                    }
                    i = q;
                }
                i
            }
            let below = k.checked_sub(1).and_then(|j| mids.get(j));
            for &t in below.into_iter().chain(mids.get(k)) {
                let m = solid_at(t);
                for i in 0..n {
                    if m.get(i) == Some(&true) && m.get((i + 1) % n) == Some(&true) {
                        let (a, b) = (root(&mut parent, i), root(&mut parent, (i + 1) % n));
                        if let Some(p) = parent.get_mut(a.max(b)) {
                            *p = a.min(b);
                        }
                    }
                }
            }
            let ids: Vec<u32> = (0..n).map(|i| root(&mut parent, i) as u32).collect();
            sheets.insert(z.to_bits(), ids);
        }
        result.insert(
            v as u32,
            Pinch {
                angles: list.iter().map(|e| e.0).collect(),
                targets: list.iter().map(|e| e.1).collect(),
                sheets,
            },
        );
    }
    result
}

/// The part left of the box `stock` (workpiece frame) by `cuts`. Errors say what went wrong in
/// words; nothing is approximated silently.
pub fn derived_part(stock: Aabb3, cuts: &[Cut]) -> Result<Mesh, String> {
    derived_part_standing(stock, cuts, &[])
}

/// [`derived_part`] on a nested sheet (issue #305, proposed): every instance of every part in
/// `standing` stays standing against the operations of the other parts, so a cut into a
/// neighbouring instance is a gouge. A part's own operations, and cuts of no particular part,
/// remove from it as before.
pub fn derived_part_standing(
    stock: Aabb3,
    cuts: &[Cut],
    standing: &[Standing],
) -> Result<Mesh, String> {
    let (zb, zt) = (stock.min.z, stock.max.z);
    let (x0, y0, x1, y1) = (stock.min.x, stock.min.y, stock.max.x, stock.max.y);
    if !(x1 > x0 && y1 > y0 && zt > zb) {
        return Err("the stock has no volume".to_owned());
    }
    let mut rings = vec![vec![
        Vec2::new(x0, y0),
        Vec2::new(x1, y0),
        Vec2::new(x1, y1),
        Vec2::new(x0, y1),
    ]];
    for c in cuts {
        match &c.removal {
            Removal::Inside(r) | Removal::Outside(r) | Removal::Inset { rings: r, .. } => {
                rings.extend(r.iter().cloned())
            }
            Removal::Carve(k) => rings.extend(k.rings.iter().cloned()),
            Removal::Everywhere => {}
        }
    }
    for s in standing {
        rings.extend(s.rings.iter().cloned());
    }
    // Tiles keep every face, and so every triangle, small: ear clipping fans long slivers
    // across a large face, and the oracle rasterises each triangle over its bounding box. Tile
    // edges between faces left at one height make no walls.
    let tile = TILE.max(((x1 - x0) * (y1 - y0) / MAX_TILES as f64).sqrt());
    let (nx, ny) = (
        ((x1 - x0) / tile).ceil().max(1.0) as usize,
        ((y1 - y0) / tile).ceil().max(1.0) as usize,
    );
    let at = |i: usize, n: usize, a: f64, b: f64| {
        if i >= n {
            b
        } else {
            a + (b - a) * i as f64 / n as f64
        }
    };
    for i in 0..nx {
        for j in 0..ny {
            let (ax, bx) = (at(i, nx, x0, x1), at(i + 1, nx, x0, x1));
            let (ay, by) = (at(j, ny, y0, y1), at(j + 1, ny, y0, y1));
            rings.push(vec![
                Vec2::new(ax, ay),
                Vec2::new(bx, ay),
                Vec2::new(bx, by),
                Vec2::new(ax, by),
            ]);
        }
    }
    let arr = arrange(&rings, MAX_SEGMENTS).map_err(|e| format!("splitting the stock: {e}"))?;
    let pts = &arr.vertices;
    let inside_stock = |p: Vec2| p.x > x0 && p.x < x1 && p.y > y0 && p.y < y1;

    // Faces: triangles, area and the height each is left at (`None`: nothing left).
    let mut tris: Vec<Vec<[u32; 3]>> = Vec::with_capacity(arr.faces.len());
    let mut height: Vec<Option<f64>> = Vec::with_capacity(arr.faces.len());
    // A point inside each face within the stock (`None`: outside it).
    let mut samples: Vec<Option<Vec2>> = Vec::with_capacity(arr.faces.len());
    let mut stock_area = 0.0;
    for f in &arr.faces {
        let t = triangulate(pts, &f.outer, &f.holes)
            .map_err(|e| format!("triangulating the part: {e}"))?;
        let corner = |i: u32| pts.get(i as usize).copied().unwrap_or_default();
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(corner);
            (b - a).cross(c - a) / 2.0
        };
        let sample = t
            .iter()
            .max_by(|a, b| area(a).total_cmp(&area(b)))
            .map(|t| {
                let [a, b, c] = t.map(corner);
                (a + b + c) * (1.0 / 3.0)
            });
        let h = match sample {
            Some(p) if inside_stock(p) => {
                stock_area += t.iter().map(area).sum::<f64>();
                let h = cuts
                    .iter()
                    .filter(|c| c.lowers(p, standing))
                    .map(|c| c.bottom)
                    .fold(zt, f64::min);
                (h > zb + 1e-9).then_some(h)
            }
            _ => None,
        };
        samples.push(sample.filter(|&p| inside_stock(p)));
        tris.push(t);
        height.push(h);
    }
    // The faces inside the stock must tile it: a gap would be material the oracle never sees.
    let want = (x1 - x0) * (y1 - y0);
    if (stock_area - want).abs() > 1e-6 * want.max(1.0) {
        return Err(format!(
            "the faces cover {stock_area} mm² of the {want} mm² stock"
        ));
    }

    if cuts
        .iter()
        .any(|c| matches!(c.removal, Removal::Carve(_) | Removal::Inset { .. }))
    {
        let cells = crate::sloped::cells(stock, cuts, standing, pts, &tris, &height, &samples)?;
        return crate::terrain::terrain(stock, &cells);
    }

    // Heights meeting at each 2D vertex.
    let face_h = |f: Option<u32>| f.and_then(|f| height.get(f as usize).copied().flatten());
    let mut at: Vec<Vec<f64>> = vec![vec![zb]; pts.len()];
    for (f, face) in arr.faces.iter().enumerate() {
        if let Some(h) = face_h(Some(f as u32)) {
            for &v in face.outer.iter().chain(face.holes.iter().flatten()) {
                if let Some(list) = at.get_mut(v as usize) {
                    list.push(h);
                }
            }
        }
    }
    for list in &mut at {
        list.sort_by(f64::total_cmp);
        list.dedup();
    }

    let pinches = pinches(&arr, &at, &|f| face_h(f).unwrap_or(zb));
    // The sheet of a 2D vertex at height z for the sector a triangle or wall lies in: 0 except
    // at pinches.
    let sheet = |v: u32, z: f64, sector: usize| -> u32 {
        pinches
            .get(&v)
            .and_then(|p| p.sheets.get(&z.to_bits()))
            .and_then(|s| s.get(sector))
            .copied()
            .unwrap_or(0)
    };
    let sector_towards = |v: u32, d: Vec2| -> usize {
        pinches
            .get(&v)
            .map_or(0, |p| p.sector_of(pathcraft_geom::m::atan2(d.y, d.x)))
    };
    let mut verts: Vec<Vec3> = Vec::new();
    let mut ids: BTreeMap<(u32, u64, u32), u32> = BTreeMap::new();
    let mut vid = |v: u32, z: f64, sheet: u32| -> u32 {
        *ids.entry((v, z.to_bits(), sheet)).or_insert_with(|| {
            let p = pts.get(v as usize).copied().unwrap_or_default();
            verts.push(Vec3::new(p.x, p.y, z));
            (verts.len() - 1) as u32
        })
    };
    let mut out: Vec<[u32; 3]> = Vec::new();
    for (f, t) in tris.iter().enumerate() {
        let Some(h) = face_h(Some(f as u32)) else {
            continue;
        };
        for tri in t {
            let corner = |i: u32| pts.get(i as usize).copied().unwrap_or_default();
            let mid = (corner(tri[0]) + corner(tri[1]) + corner(tri[2])) * (1.0 / 3.0);
            let s = tri.map(|v| sector_towards(v, mid - corner(v)));
            let [a, b, c] = *tri;
            out.push([
                vid(a, h, sheet(a, h, s[0])),
                vid(b, h, sheet(b, h, s[1])),
                vid(c, h, sheet(c, h, s[2])),
            ]);
            out.push([
                vid(a, zb, sheet(a, zb, s[0])),
                vid(c, zb, sheet(c, zb, s[2])),
                vid(b, zb, sheet(b, zb, s[1])),
            ]);
        }
    }
    for e in &arr.edges {
        let (hl, hr) = (face_h(e.left).unwrap_or(zb), face_h(e.right).unwrap_or(zb));
        if hl == hr {
            continue;
        }
        // The higher side is on the left of u → v; the wall faces right.
        let (u, v, lo, hi) = if hl > hr {
            (e.a, e.b, hr, hl)
        } else {
            (e.b, e.a, hl, hr)
        };
        let chain = |w: u32| -> Vec<f64> {
            at.get(w as usize)
                .map(|l| l.iter().copied().filter(|&z| z >= lo && z <= hi).collect())
                .unwrap_or_default()
        };
        let (cu, cv) = (chain(u), chain(v));
        // The higher face's sector at each end: left of u → v at u, right of v → u at v.
        let (su, sv) = (
            pinches.get(&u).map_or(0, |p| p.left_of(v)),
            pinches.get(&v).map_or(0, |p| p.right_of(u)),
        );
        let mut vid = |w: u32, z: f64| {
            let s = if w == u {
                sheet(u, z, su)
            } else {
                sheet(v, z, sv)
            };
            vid(w, z, s)
        };
        let (mut i, mut j) = (0usize, 0usize);
        while i + 1 < cu.len() || j + 1 < cv.len() {
            let (Some(&zu), Some(&zv)) = (cu.get(i), cv.get(j)) else {
                break;
            };
            let up_v = match (cu.get(i + 1), cv.get(j + 1)) {
                (Some(&nu), Some(&nv)) => nv <= nu,
                (None, Some(_)) => true,
                _ => false,
            };
            if up_v {
                let nv = cv.get(j + 1).copied().unwrap_or(zv);
                out.push([vid(u, zu), vid(v, zv), vid(v, nv)]);
                j += 1;
            } else {
                let nu = cu.get(i + 1).copied().unwrap_or(zu);
                out.push([vid(u, zu), vid(v, zv), vid(u, nu)]);
                i += 1;
            }
        }
    }

    closed_mesh(verts, out)
}

/// The mesh of `verts` and `out` after checking that every edge is used exactly twice, once
/// each way: closed, edge-manifold and consistently oriented.
pub(crate) fn closed_mesh(verts: Vec<Vec3>, out: Vec<[u32; 3]>) -> Result<Mesh, String> {
    let mut directed: Vec<(u32, u32)> = out
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .collect();
    directed.sort_unstable();
    for w in directed.windows(2) {
        if let [p, q] = w
            && p == q
        {
            let at = verts.get(p.0 as usize).copied().unwrap_or(Vec3::ZERO);
            return Err(format!(
                "the derived part is not a manifold solid near {at} (regions touching at a point?)"
            ));
        }
    }
    for &(a, b) in &directed {
        if directed.binary_search(&(b, a)).is_err() {
            let at = verts.get(a as usize).copied().unwrap_or(Vec3::ZERO);
            return Err(format!("the derived part is not closed near {at}"));
        }
    }
    if out.is_empty() {
        return Err("the operations remove all of the stock".to_owned());
    }
    Mesh::new(verts, out).map_err(|e| format!("the derived part: {e}"))
}

#[cfg(test)]
mod tests;
