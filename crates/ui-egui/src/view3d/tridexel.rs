//! The thread region's tri-dexel stock in playback (M5.49, D92): where the oracle judged a
//! thread mill's moves on the region's tri-dexel columns, `sim.stock` and `sim.advance` return
//! those columns, and the view draws them as the engine's mesh of them
//! (`pathcraft_engine::sim_region::RegionColumns::mesh`, the mesh the engine's comparison test
//! checks against the oracle), so a milled thread shows. The height field leaves the region's
//! cells out ([`covers`]), and the region's mesh stands in their place, in the stock's colours:
//! a face is cut unless it is the stock's own top or bottom.
//!
//! The mesh has a quad per face of a column's material (runs of equal faces along a row are one
//! quad), so a thread's region is large (about 2.7 M triangles for an M6 × 1 hole 10 mm deep,
//! about a second to build); past `MAX_REGION_TRIANGLES` it is not drawn and
//! [`RegionDraw::note`] says why, in the playback bar. The grid leaves out only the cells of a
//! region whose mesh is drawn, so a region without one shows the grid there, never a hole.
//!
//! A mesh is built on a worker thread ([`RegionJob`]), so playback through a thread does not
//! stop the frame. While it is built the mesh shown stays, with the grid left out over its own
//! cells: playing through a thread the region changes faster than a mesh is built (about a
//! second for an M6 × 1 hole), so a finished mesh of an older region is shown too, and the
//! next one is built from the latest region. The bar says when a mesh is being built.
//! Each mesh has its own version from one counter for the whole process ([`next_version`]),
//! so the GPU never takes one playback's mesh for another's.

use super::playback::STOCK_VERTEX_BYTES;
use pathcraft_engine::sim_region::MAX_REGION_TRIANGLES;
use pathcraft_engine::sim_region::RegionColumns;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

/// The region's mesh as the GPU draws it: stock vertices ([`STOCK_VERTEX_BYTES`] each:
/// position relative to the scene origin, normal, cut flag) and `u32` indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegionDraw {
    pub vertices: Vec<u8>,
    pub indices: Vec<u8>,
    pub index_count: u32,
    /// Why the region is not drawn: the oracle could not follow it, or its mesh is too large.
    pub note: Option<String>,
}

/// The mesh of `r` relative to `origin`, for a stock from `bottom` to `top` (module docs).
pub fn region_draw(r: &RegionColumns, origin: [f64; 3], bottom: f64, top: f64) -> RegionDraw {
    region_draw_capped(r, origin, bottom, top, MAX_REGION_TRIANGLES)
}

/// [`region_draw`] with at most `max_triangles` triangles: past it nothing is drawn and the
/// note says why.
pub fn region_draw_capped(
    r: &RegionColumns,
    origin: [f64; 3],
    bottom: f64,
    top: f64,
    max_triangles: usize,
) -> RegionDraw {
    let m = r.mesh(max_triangles);
    let Ok(index_count) = u32::try_from(m.indices.len()) else {
        return RegionDraw {
            note: Some("the thread region's mesh has too many indices".to_owned()),
            ..RegionDraw::default()
        };
    };
    let eps = 1e-6 * (top - bottom).abs().max(1.0);
    let mut vertices = Vec::with_capacity(m.positions.len() / 3 * STOCK_VERTEX_BYTES);
    // The engine writes four vertices per quad, a quad's two triangles over them.
    for quad in m.positions.as_chunks::<12>().0 {
        let p =
            |k: usize| [0, 1, 2].map(|c| f64::from(quad.get(k * 3 + c).copied().unwrap_or(0.0)));
        let (a, b, c) = (p(0), p(1), p(2));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = if len > 0.0 {
            n.map(|x| x / len)
        } else {
            [0.0, 0.0, 1.0]
        };
        // The stock's own top and bottom stay uncut; every other face was cut.
        let z = a[2];
        let cut = if n[2] > 0.5 {
            z < top - eps
        } else if n[2] < -0.5 {
            z > bottom + eps
        } else {
            true
        };
        for k in 0..4 {
            let q = p(k);
            let values = [q[0] - origin[0], q[1] - origin[1], q[2] - origin[2]]
                .into_iter()
                .chain(n)
                .chain([if cut { 1.0 } else { 0.0 }]);
            for x in values {
                vertices.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
    }
    let indices = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    RegionDraw {
        vertices,
        indices,
        index_count,
        note: m.unsupported,
    }
}

/// A new version for a region's mesh, unique in the process (module docs).
pub fn next_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A region's mesh being built on a worker thread (module docs).
pub struct RegionJob {
    /// The region it is built for.
    pub region: Arc<RegionColumns>,
    rx: mpsc::Receiver<RegionDraw>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for RegionJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegionJob")
            .field("columns", &self.region.columns.len())
            .finish_non_exhaustive()
    }
}

impl RegionJob {
    /// Starts building the mesh of `region` ([`region_draw_capped`]).
    pub fn start(
        region: Arc<RegionColumns>,
        origin: [f64; 3],
        bottom: f64,
        top: f64,
        max_triangles: usize,
    ) -> Result<RegionJob, String> {
        let (tx, rx) = mpsc::channel();
        let r = Arc::clone(&region);
        let handle = std::thread::Builder::new()
            .name("pathcraft thread region mesh".to_owned())
            .spawn(move || {
                // The receiver may be gone (the playback closed): nothing to tell.
                let _ = tx.send(region_draw_capped(&r, origin, bottom, top, max_triangles));
            })
            .map_err(|e| format!("the thread region's mesh could not start: {e}"))?;
        Ok(RegionJob {
            region,
            rx,
            handle: Some(handle),
        })
    }

    /// The mesh once it is built (`block`: waits for it); `None` while it is being built. A
    /// worker that stopped without one is an error, never a hang.
    pub fn poll(&mut self, block: bool) -> Option<Result<RegionDraw, String>> {
        let got = if block {
            self.rx.recv().ok()
        } else {
            match self.rx.try_recv() {
                Ok(d) => Some(d),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let joined = self.handle.take().map(std::thread::JoinHandle::join);
        Some(match (got, joined) {
            (Some(d), _) => Ok(d),
            (None, Some(Err(_))) => Err("building the thread region's mesh failed".to_owned()),
            (None, _) => Err("the thread region's mesh did not come".to_owned()),
        })
    }
}

/// Whether the point `(x, y)` of the workpiece frame lies over a column of the region.
pub fn covers(r: &RegionColumns, x: f64, y: f64) -> bool {
    let c = r.cell;
    let (i, j) = ((x / c).floor(), (y / c).floor());
    i.is_finite() && j.is_finite() && r.columns.contains_key(&(i as i64, j as i64))
}

/// The rectangle `[x0, y0, x1, y1]` of the workpiece frame the region's cells cover; `None`
/// without columns.
pub fn bounds(r: &RegionColumns) -> Option<[f64; 4]> {
    let c = r.cell;
    let mut it = r.columns.keys();
    let &(i, j) = it.next()?;
    let mut b = [i, j, i, j];
    for &(i, j) in it {
        b = [b[0].min(i), b[1].min(j), b[2].max(i), b[3].max(j)];
    }
    Some([
        b[0] as f64 * c,
        b[1] as f64 * c,
        (b[2] as f64 + 1.0) * c,
        (b[3] as f64 + 1.0) * c,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Two columns side by side, one with a groove: the mesh's faces are cut except the stock's
    /// own top and bottom, and the cells it covers are the region's.
    #[test]
    fn a_region_draws_cut_faces_and_covers_its_cells() {
        let r = RegionColumns {
            cell: 0.5,
            columns: BTreeMap::from([
                ((0, 0), vec![(-10.0, 0.0)]),
                ((1, 0), vec![(-10.0, -6.0), (-5.0, 0.0)]),
            ]),
            unsupported: None,
        };
        let d = region_draw(&r, [0.0; 3], -10.0, 0.0);
        assert!(d.note.is_none());
        assert_eq!(d.vertices.len() % (4 * STOCK_VERTEX_BYTES), 0);
        let floats: Vec<f32> = d
            .vertices
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let verts: Vec<&[f32]> = floats.chunks(7).collect();
        // The groove's floor and ceiling (z −6 facing up, −5 facing down) are cut; the tops at
        // 0 and bottoms at −10 are not.
        for v in &verts {
            let (z, nz, cut) = (v[2], v[5], v[6]);
            if nz > 0.5 && z == 0.0 || nz < -0.5 && z == -10.0 {
                assert_eq!(cut, 0.0, "{v:?}");
            } else {
                assert_eq!(cut, 1.0, "{v:?}");
            }
        }
        assert!(verts.iter().any(|v| v[2] == -6.0 && v[5] > 0.5));
        assert_eq!(d.index_count as usize * 4, d.indices.len());
        assert!(covers(&r, 0.75, 0.25) && covers(&r, 0.1, 0.4));
        assert!(!covers(&r, 1.1, 0.25) && !covers(&r, 0.25, -0.1));
        assert_eq!(bounds(&r), Some([0.0, 0.0, 1.0, 0.5]));
        // Past the triangle cap: nothing drawn, and the note says why.
        let capped = region_draw_capped(&r, [0.0; 3], -10.0, 0.0, 3);
        assert!(capped.vertices.is_empty() && capped.indices.is_empty());
        assert_eq!(capped.index_count, 0);
        assert!(capped.note.unwrap().contains("more than 3 triangles"));
    }
}
