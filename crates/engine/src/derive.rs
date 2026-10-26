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
}

/// One operation's removal and the height it leaves (`bottom`, workpiece frame).
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub removal: Removal,
    pub bottom: f64,
}

fn even_odd(rings: &[Vec<Vec2>], p: Vec2) -> bool {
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
    fn removes(&self, p: Vec2) -> bool {
        match &self.removal {
            Removal::Inside(r) => even_odd(r, p),
            Removal::Outside(r) => !even_odd(r, p),
            Removal::Everywhere => true,
        }
    }
}

/// The part left of the box `stock` (workpiece frame) by `cuts`. Errors say what went wrong in
/// words; nothing is approximated silently.
pub fn derived_part(stock: Aabb3, cuts: &[Cut]) -> Result<Mesh, String> {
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
        if let Removal::Inside(r) | Removal::Outside(r) = &c.removal {
            rings.extend(r.iter().cloned());
        }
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
                    .filter(|c| c.removes(p))
                    .map(|c| c.bottom)
                    .fold(zt, f64::min);
                (h > zb + 1e-9).then_some(h)
            }
            _ => None,
        };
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

    let mut verts: Vec<Vec3> = Vec::new();
    let mut ids: BTreeMap<(u32, u64), u32> = BTreeMap::new();
    let mut vid = |v: u32, z: f64| -> u32 {
        *ids.entry((v, z.to_bits())).or_insert_with(|| {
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
        for &[a, b, c] in t {
            out.push([vid(a, h), vid(b, h), vid(c, h)]);
            out.push([vid(a, zb), vid(c, zb), vid(b, zb)]);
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

    // Every edge exactly twice, once each way: closed, edge-manifold and consistently oriented.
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
