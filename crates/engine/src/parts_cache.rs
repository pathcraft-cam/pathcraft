//! Imported parts kept between commands (M2e.11, architecture §9 "Reuse"). Every command that
//! reads a job's parts (`job.run`, `view.scene`, `op.region`, `sim.*`, `part.transform`) reads
//! and hashes each part file every time, but imports it (parse, tessellate, validate, place in
//! the job frame) only when the session has no import of the same bytes read the same way.
//!
//! The key is the resolved path, the file's SHA-256 as just read, the format, the units it is
//! read in and the job's transform (bit for bit): a file edited on disk hashes differently and
//! is imported again; a part placed elsewhere is a different entry. The path is in the key
//! because the import's diagnostics name it. An import that fails is never kept, so a malformed
//! file fails the same way every time. Imports are deterministic, so a kept part and its
//! diagnostics are those a fresh import gives. Solids are shared (`Arc`), never copied.
//!
//! **Bound.** At most [`MAX_PARTS`] parts and about [`MAX_BYTES`] of geometry; the least recently
//! used goes first, and a part larger than the byte bound is not kept. The cache sits behind a
//! `Mutex` because commands read parts through `&Ctx`; a poisoned lock (a panic while it was
//! held, caught by the front end's guard) is a miss, never a stale part.

use crate::Diagnostic;
use crate::faces::Faces;
use crate::load::PartGeom;
use pathcraft_job::Part;
use pathcraft_job::PartFormat;
use pathcraft_job::Units;
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;

/// The most parts kept.
pub const MAX_PARTS: usize = 8;
/// About the most bytes of geometry kept (vertices, triangles, curve vertices).
pub const MAX_BYTES: usize = 512 << 20;

/// What makes two imports the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Key {
    path: String,
    sha256: String,
    format: PartFormat,
    units: Units,
    transform: [[u64; 4]; 3],
}

impl Key {
    /// The key of `part` read from `path` with content hash `sha256`.
    pub(crate) fn of(path: &str, sha256: &str, part: &Part) -> Key {
        Key {
            path: path.to_owned(),
            sha256: sha256.to_owned(),
            format: part.source.format,
            units: part.units_in_file,
            transform: part.transform.map(|row| row.map(f64::to_bits)),
        }
    }
}

struct Entry {
    key: Key,
    geom: PartGeom,
    /// The faces of a solid the import knows (`crate::faces`); a face is a run of triangles,
    /// which a placement in the job frame keeps, so they are the entry's whatever its transform.
    faces: Arc<Faces>,
    /// The import's own diagnostics (bounding box, import warnings).
    diagnostics: Vec<Diagnostic>,
    bytes: usize,
}

#[derive(Default)]
struct Inner {
    /// Least recently used first.
    entries: VecDeque<Entry>,
    /// Parts imported (cache misses) in this session.
    imports: u64,
}

/// The session's imported parts.
#[derive(Default)]
pub struct Parts {
    inner: Mutex<Inner>,
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Parts");
        if let Ok(inner) = self.inner.lock() {
            d.field("kept", &inner.entries.len())
                .field("imports", &inner.imports);
        }
        d.finish()
    }
}

/// About how many bytes `geom` holds.
fn size_of(geom: &PartGeom) -> usize {
    match geom {
        PartGeom::Solid(m) => m
            .vertices()
            .len()
            .saturating_mul(24)
            .saturating_add(m.triangle_count().saturating_mul(12)),
        PartGeom::Drawing { curves, .. } => curves
            .iter()
            .fold(0usize, |n, c| n.saturating_add(c.vertices().len()))
            .saturating_mul(24),
    }
}

impl Parts {
    /// The kept import for `key`, marked most recently used; `None` counts an import.
    pub(crate) fn get(&self, key: &Key) -> Option<(PartGeom, Arc<Faces>, Vec<Diagnostic>)> {
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        match inner.entries.iter().position(|e| e.key == *key) {
            Some(i) => {
                let e = inner.entries.remove(i)?;
                let hit = (e.geom.clone(), Arc::clone(&e.faces), e.diagnostics.clone());
                inner.entries.push_back(e);
                Some(hit)
            }
            None => {
                inner.imports = inner.imports.saturating_add(1);
                None
            }
        }
    }

    /// Keeps a successful import, dropping the least recently used parts beyond the bounds.
    pub(crate) fn insert(
        &self,
        key: Key,
        geom: &PartGeom,
        faces: &Arc<Faces>,
        diagnostics: &[Diagnostic],
    ) {
        self.insert_within(key, geom, faces, diagnostics, MAX_PARTS, MAX_BYTES);
    }

    /// [`Parts::insert`] with the bounds given (the tests' small ones).
    fn insert_within(
        &self,
        key: Key,
        geom: &PartGeom,
        faces: &Arc<Faces>,
        diagnostics: &[Diagnostic],
        max_parts: usize,
        max_bytes: usize,
    ) {
        let bytes = size_of(geom).saturating_add(faces.len().saturating_mul(8));
        if bytes > max_bytes || max_parts == 0 {
            return;
        }
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        inner.entries.retain(|e| e.key != key);
        let mut total = inner
            .entries
            .iter()
            .fold(bytes, |n, e| n.saturating_add(e.bytes));
        while inner.entries.len() >= max_parts || total > max_bytes {
            let Some(old) = inner.entries.pop_front() else {
                break;
            };
            total = total.saturating_sub(old.bytes);
        }
        inner.entries.push_back(Entry {
            key,
            geom: geom.clone(),
            faces: Arc::clone(faces),
            diagnostics: diagnostics.to_vec(),
            bytes,
        });
    }

    /// How many part imports this session ran (the rest came from the cache).
    pub fn imports(&self) -> u64 {
        self.inner.lock().map_or(0, |i| i.imports)
    }

    /// How many parts are kept.
    pub fn len(&self) -> usize {
        self.inner.lock().map_or(0, |i| i.entries.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vec2;
    use pathcraft_geom::Vertex;

    fn part(path: &str) -> Part {
        serde_json::from_value(serde_json::json!({
            "id": "p", "source": { "path": path, "sha256": "0".repeat(64), "format": "dxf" }
        }))
        .unwrap()
    }

    /// A drawing of one closed loop with `n` vertices (a staircase): `24 n` bytes.
    fn drawing(n: usize) -> PartGeom {
        let vs = (0..n)
            .map(|i| {
                let (x, y) = ((i / 2 + i % 2) as f64, (i / 2) as f64);
                Vertex::line(Vec2::new(x, y))
            })
            .chain([Vertex::line(Vec2::new(-1.0, n as f64))])
            .collect();
        PartGeom::Drawing {
            curves: vec![Polyline::new(vs, true).unwrap()],
            z: 0.0,
        }
    }

    #[test]
    fn the_bounds_drop_the_least_recently_used_part() {
        let cache = Parts::default();
        let key = |i: usize| Key::of(&format!("p{i}.dxf"), "abc", &part("x.dxf"));
        let geom = drawing(9); // 10 vertices: 240 bytes
        let none = Arc::new(Faces::default());
        for i in 0..3 {
            assert!(cache.get(&key(i)).is_none());
            cache.insert_within(key(i), &geom, &none, &[], 2, 10_000);
        }
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.imports(), 3);
        assert!(cache.get(&key(0)).is_none(), "the oldest went first");
        // A hit makes a part the most recently used: p1 stays, p2 goes.
        assert_eq!(cache.get(&key(1)).map(|h| h.0), Some(geom.clone()));
        cache.insert_within(key(3), &geom, &none, &[], 2, 10_000);
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_none());
        // The byte bound: two parts of 240 bytes do not fit in 400.
        let small = Parts::default();
        small.insert_within(key(0), &geom, &none, &[], 8, 400);
        small.insert_within(key(1), &geom, &none, &[], 8, 400);
        assert_eq!(small.len(), 1);
        assert!(small.get(&key(1)).is_some());
        // A part larger than the bound is not kept at all.
        small.insert_within(key(2), &drawing(100), &none, &[], 8, 400);
        assert_eq!(small.len(), 1);
        assert!(small.get(&key(2)).is_none());
    }

    #[test]
    fn every_input_of_an_import_is_in_its_key() {
        let p = part("x.dxf");
        let base = Key::of("x.dxf", "abc", &p);
        assert_eq!(base, Key::of("x.dxf", "abc", &p));
        assert_ne!(base, Key::of("y.dxf", "abc", &p));
        assert_ne!(base, Key::of("x.dxf", "abd", &p));
        let mut q = p.clone();
        q.units_in_file = Units::Inch;
        assert_ne!(base, Key::of("x.dxf", "abc", &q));
        let mut q = p.clone();
        q.source.format = PartFormat::Svg;
        assert_ne!(base, Key::of("x.dxf", "abc", &q));
        let mut q = p.clone();
        q.transform[0][3] = 1e-12;
        assert_ne!(base, Key::of("x.dxf", "abc", &q));
        // -0.0 is a different placement bit for bit: a miss, never a wrong hit.
        let mut q = p;
        q.transform[1][3] = -0.0;
        assert_ne!(base, Key::of("x.dxf", "abc", &q));
    }
}
