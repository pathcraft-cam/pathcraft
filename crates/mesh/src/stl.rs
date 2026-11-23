//! STL import and export, binary and ASCII, from and to bytes.
//!
//! Source: 3D Systems, "StereoLithography Interface Specification" (October 1989), the binary
//! and ASCII STL layouts; P. Burns, "Automated Fabrication" (1993), ch. 6, on the format.
//!
//! STL carries no units, so the caller states `units_in_file` and the import converts to mm
//! (architecture §3). Every import reports the bounding box, so a wrong unit is visible.
//! Facet normals in the file are not used: tools derive orientation from the vertex order.
//! Identical vertices (bit-equal coordinates) are merged in first-appearance order, so the same
//! file always gives the same mesh.

use crate::Mesh;
use crate::MeshError;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use std::collections::BTreeMap;
use std::fmt;

/// The length unit of the coordinates in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Millimetres,
    Inches,
}

impl Units {
    pub fn to_mm(self) -> f64 {
        match self {
            Units::Millimetres => 1.0,
            Units::Inches => 25.4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Units::Millimetres => "mm",
            Units::Inches => "inch",
        }
    }
}

/// Caps on input-sized work (AGENTS.md rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_triangles: usize,
    /// Longest ASCII token (a keyword, a number or a word of the solid name), in bytes.
    pub max_token_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_triangles: 20_000_000,
            max_token_len: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Binary,
    Ascii,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// Bytes after the last triangle of a binary file; they are not read.
    TrailingBytes { count: usize },
    /// Triangles with zero area; kept, because the oracle's closed-mesh check judges them.
    DegenerateTriangles { count: usize },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Warning::TrailingBytes { count } => {
                write!(f, "{count} bytes after the last triangle were not read")
            }
            Warning::DegenerateTriangles { count } => {
                write!(f, "{count} triangles have zero area")
            }
        }
    }
}

/// What an import found; the engine turns it into diagnostics, including the bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    pub format: Format,
    pub units_in_file: Units,
    pub triangles: usize,
    pub vertices: usize,
    /// In millimetres, after unit conversion.
    pub bbox: Aabb3,
    pub warnings: Vec<Warning>,
}

impl fmt::Display for ImportReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fmt_name = match self.format {
            Format::Binary => "binary",
            Format::Ascii => "ASCII",
        };
        let s = self.bbox.size();
        write!(
            f,
            "STL ({fmt_name}, units in file: {}): {} triangles, {} vertices; bounding box {} to {} mm, size {} x {} x {} mm",
            self.units_in_file.name(),
            self.triangles,
            self.vertices,
            self.bbox.min,
            self.bbox.max,
            s.x,
            s.y,
            s.z
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StlError {
    /// Shorter than a binary header and not ASCII STL.
    TooShort {
        len: usize,
    },
    /// The binary header declares more triangles than the file holds.
    Truncated {
        declared: u32,
        needed: u64,
        len: usize,
    },
    TooManyTriangles {
        limit: usize,
    },
    /// A binary triangle (0-based) with a NaN or infinite coordinate.
    NonFiniteBinary {
        triangle: usize,
    },
    /// ASCII: something other than what the grammar expects at this line (1-based).
    Syntax {
        line: usize,
        expected: &'static str,
        found: String,
    },
    /// ASCII: a number that does not parse, or is NaN or infinite.
    BadNumber {
        line: usize,
        text: String,
    },
    /// ASCII: the text ends inside a solid.
    UnexpectedEnd {
        expected: &'static str,
    },
    TokenTooLong {
        line: usize,
        limit: usize,
    },
    /// ASCII: a byte outside printable ASCII and whitespace.
    NotAscii {
        line: usize,
    },
    Mesh(MeshError),
}

impl fmt::Display for StlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StlError::TooShort { len } => write!(
                f,
                "{len} bytes is too short for binary STL (84-byte header) and the file is not ASCII STL"
            ),
            StlError::Truncated {
                declared,
                needed,
                len,
            } => write!(
                f,
                "binary STL declares {declared} triangles ({needed} bytes) but the file has {len} bytes"
            ),
            StlError::TooManyTriangles { limit } => {
                write!(
                    f,
                    "more than {limit} triangles; the import limit is {limit}"
                )
            }
            StlError::NonFiniteBinary { triangle } => {
                write!(f, "triangle {triangle} has a NaN or infinite coordinate")
            }
            StlError::Syntax {
                line,
                expected,
                found,
            } => {
                write!(f, "line {line}: expected {expected}, found `{found}`")
            }
            StlError::BadNumber { line, text } => {
                write!(f, "line {line}: `{text}` is not a finite number")
            }
            StlError::UnexpectedEnd { expected } => {
                write!(f, "the file ends where {expected} was expected")
            }
            StlError::TokenTooLong { line, limit } => {
                write!(f, "line {line}: a word longer than {limit} bytes")
            }
            StlError::NotAscii { line } => {
                write!(
                    f,
                    "line {line}: a byte that is not printable ASCII in an ASCII STL file"
                )
            }
            StlError::Mesh(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StlError {}

const HEADER_LEN: usize = 80;
const PREFIX_LEN: usize = HEADER_LEN + 4;
const RECORD_LEN: usize = 50;

/// Reads an STL file from bytes; binary or ASCII is detected from the content.
pub fn read(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
) -> Result<(Mesh, ImportReport), StlError> {
    let (raw, format, mut warnings) = match detect(bytes) {
        Format::Binary => {
            let (tris, trailing) = read_binary(bytes, limits)?;
            let w = if trailing > 0 {
                vec![Warning::TrailingBytes { count: trailing }]
            } else {
                vec![]
            };
            (tris, Format::Binary, w)
        }
        Format::Ascii => (read_ascii(bytes, limits)?, Format::Ascii, vec![]),
    };
    let mesh = weld(&raw, units_in_file.to_mm())?;
    let degenerate = mesh.degenerate_count();
    if degenerate > 0 {
        warnings.push(Warning::DegenerateTriangles { count: degenerate });
    }
    let report = ImportReport {
        format,
        units_in_file,
        triangles: mesh.triangle_count(),
        vertices: mesh.vertices().len(),
        bbox: mesh.bbox(),
        warnings,
    };
    Ok((mesh, report))
}

/// Binary when the size matches the declared triangle count exactly (some binary files start
/// their header with "solid"); otherwise ASCII when the text starts with `solid`.
fn detect(bytes: &[u8]) -> Format {
    if let Some(n) = declared_count(bytes)
        && PREFIX_LEN as u64 + u64::from(n) * RECORD_LEN as u64 == bytes.len() as u64
    {
        return Format::Binary;
    }
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let head = bytes
        .get(start..start.saturating_add(5))
        .unwrap_or_default();
    if head.eq_ignore_ascii_case(b"solid") {
        Format::Ascii
    } else {
        Format::Binary
    }
}

fn declared_count(bytes: &[u8]) -> Option<u32> {
    let c = bytes.get(HEADER_LEN..PREFIX_LEN)?;
    Some(u32::from_le_bytes(c.try_into().ok()?))
}

type RawTriangle = [Vec3; 3];

fn read_binary(bytes: &[u8], limits: Limits) -> Result<(Vec<RawTriangle>, usize), StlError> {
    let declared = declared_count(bytes).ok_or(StlError::TooShort { len: bytes.len() })?;
    if declared as usize > limits.max_triangles {
        return Err(StlError::TooManyTriangles {
            limit: limits.max_triangles,
        });
    }
    let needed = PREFIX_LEN as u64 + u64::from(declared) * RECORD_LEN as u64;
    let body = usize::try_from(needed)
        .ok()
        .and_then(|end| bytes.get(PREFIX_LEN..end))
        .ok_or(StlError::Truncated {
            declared,
            needed,
            len: bytes.len(),
        })?;
    let mut tris = Vec::with_capacity(declared as usize);
    for (i, rec) in body.as_chunks::<RECORD_LEN>().0.iter().enumerate() {
        let f = |k: usize| -> f64 {
            let at = 12 + 4 * k; // skip the 12-byte facet normal
            rec.get(at..at + 4)
                .and_then(|b| b.try_into().ok())
                .map_or(f64::NAN, |b| f64::from(f32::from_le_bytes(b)))
        };
        let tri = [
            Vec3::new(f(0), f(1), f(2)),
            Vec3::new(f(3), f(4), f(5)),
            Vec3::new(f(6), f(7), f(8)),
        ];
        if !tri.iter().all(|v| v.is_finite()) {
            return Err(StlError::NonFiniteBinary { triangle: i });
        }
        tris.push(tri);
    }
    Ok((tris, bytes.len() - body.len() - PREFIX_LEN))
}

/// Whitespace-separated words with their 1-based line numbers.
struct Words<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    max_len: usize,
}

impl<'a> Words<'a> {
    fn next(&mut self) -> Result<Option<(&'a str, usize)>, StlError> {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b'\n' {
                self.line += 1;
            } else if !b.is_ascii_whitespace() {
                break;
            }
            self.pos += 1;
        }
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() {
                break;
            }
            if !b.is_ascii_graphic() {
                return Err(StlError::NotAscii { line: self.line });
            }
            self.pos += 1;
            if self.pos - start > self.max_len {
                return Err(StlError::TokenTooLong {
                    line: self.line,
                    limit: self.max_len,
                });
            }
        }
        let word = self.bytes.get(start..self.pos).unwrap_or_default();
        if word.is_empty() {
            return Ok(None);
        }
        // Only printable ASCII got here, so this cannot fail.
        let word = std::str::from_utf8(word).map_err(|_| StlError::NotAscii { line: self.line })?;
        Ok(Some((word, self.line)))
    }

    fn expect(&mut self, keyword: &'static str) -> Result<(), StlError> {
        match self.next()? {
            Some((w, _)) if w.eq_ignore_ascii_case(keyword) => Ok(()),
            Some((w, line)) => Err(StlError::Syntax {
                line,
                expected: keyword,
                found: w.to_owned(),
            }),
            None => Err(StlError::UnexpectedEnd { expected: keyword }),
        }
    }

    fn number(&mut self) -> Result<f64, StlError> {
        match self.next()? {
            Some((w, line)) => match w.parse::<f64>() {
                Ok(x) if x.is_finite() => Ok(x),
                _ => Err(StlError::BadNumber {
                    line,
                    text: w.to_owned(),
                }),
            },
            None => Err(StlError::UnexpectedEnd {
                expected: "a number",
            }),
        }
    }

    fn vec3(&mut self) -> Result<Vec3, StlError> {
        Ok(Vec3::new(self.number()?, self.number()?, self.number()?))
    }
}

fn read_ascii(bytes: &[u8], limits: Limits) -> Result<Vec<RawTriangle>, StlError> {
    let mut w = Words {
        bytes,
        pos: 0,
        line: 1,
        max_len: limits.max_token_len,
    };
    let mut tris = Vec::new();
    w.expect("solid")?;
    // One or more solids: `solid [name] facet* endsolid [name]`.
    loop {
        // The name runs up to the first `facet` or `endsolid`.
        let mut word = loop {
            match w.next()? {
                Some((x, l))
                    if x.eq_ignore_ascii_case("facet") || x.eq_ignore_ascii_case("endsolid") =>
                {
                    break (x, l);
                }
                Some(_) => {}
                None => {
                    return Err(StlError::UnexpectedEnd {
                        expected: "facet or endsolid",
                    });
                }
            }
        };
        while word.0.eq_ignore_ascii_case("facet") {
            if tris.len() >= limits.max_triangles {
                return Err(StlError::TooManyTriangles {
                    limit: limits.max_triangles,
                });
            }
            w.expect("normal")?;
            // Facet normals are not used, and some exporters write NaN there; skip them unread.
            for _ in 0..3 {
                w.next()?.ok_or(StlError::UnexpectedEnd {
                    expected: "a normal component",
                })?;
            }
            w.expect("outer")?;
            w.expect("loop")?;
            let mut tri = [Vec3::ZERO; 3];
            for v in &mut tri {
                w.expect("vertex")?;
                *v = w.vec3()?;
            }
            w.expect("endloop")?;
            w.expect("endfacet")?;
            tris.push(tri);
            word = match w.next()? {
                Some(x) => x,
                None => {
                    return Err(StlError::UnexpectedEnd {
                        expected: "facet or endsolid",
                    });
                }
            };
        }
        if !word.0.eq_ignore_ascii_case("endsolid") {
            return Err(StlError::Syntax {
                line: word.1,
                expected: "facet or endsolid",
                found: word.0.to_owned(),
            });
        }
        // An optional name follows `endsolid`; another solid may follow it.
        loop {
            match w.next()? {
                None => return Ok(tris),
                Some((x, _)) if x.eq_ignore_ascii_case("solid") => break,
                Some(_) => {}
            }
        }
    }
}

/// Merges bit-identical vertices (with -0.0 as 0.0) and converts to mm.
fn weld(raw: &[RawTriangle], scale: f64) -> Result<Mesh, StlError> {
    let key = |v: Vec3| {
        let b = |x: f64| if x == 0.0 { 0u64 } else { x.to_bits() };
        [b(v.x), b(v.y), b(v.z)]
    };
    let mut index: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(raw.len());
    for tri in raw {
        let mut t = [0u32; 3];
        for (slot, &v) in t.iter_mut().zip(tri) {
            let next = u32::try_from(vertices.len())
                .map_err(|_| StlError::Mesh(MeshError::TooManyVertices))?;
            *slot = *index.entry(key(v)).or_insert_with(|| {
                vertices.push(v * scale);
                next
            });
        }
        triangles.push(t);
    }
    Mesh::new(vertices, triangles).map_err(StlError::Mesh)
}

/// Writes binary STL in mm. Coordinates are stored as f32, as the format requires, so a round
/// trip is exact only for values that f32 represents. Facet normals come from the vertex order.
pub fn write_binary(mesh: &Mesh) -> Vec<u8> {
    let mut out = Vec::with_capacity(PREFIX_LEN + RECORD_LEN * mesh.triangle_count());
    // The header must not start with "solid", or readers may take the file for ASCII.
    let mut header = [b' '; HEADER_LEN];
    for (h, b) in header.iter_mut().zip(b"pathcraft binary STL, units: mm") {
        *h = *b;
    }
    out.extend_from_slice(&header);
    let count = u32::try_from(mesh.triangle_count()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for [a, b, c] in mesh.iter_triangles().take(count as usize) {
        let n = pathcraft_geom::UnitVec3::new((b - a).cross(c - a)).map_or(Vec3::ZERO, |u| u.get());
        for v in [n, a, b, c] {
            for x in [v.x, v.y, v.z] {
                out.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube from 0 to `s`, 12 triangles, outward winding.
    fn cube(s: f64) -> Mesh {
        let v = |x: f64, y: f64, z: f64| Vec3::new(x * s, y * s, z * s);
        let vertices = vec![
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(1.0, 0.0, 1.0),
            v(1.0, 1.0, 1.0),
            v(0.0, 1.0, 1.0),
        ];
        let triangles = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        Mesh::new(vertices, triangles).unwrap()
    }

    fn ascii(mesh: &Mesh, name: &str) -> String {
        let mut s = format!("solid {name}\n");
        for [a, b, c] in mesh.iter_triangles() {
            s += "  facet normal 0 0 0\n    outer loop\n";
            for p in [a, b, c] {
                s += &format!("      vertex {} {} {}\n", p.x, p.y, p.z);
            }
            s += "    endloop\n  endfacet\n";
        }
        s + &format!("endsolid {name}\n")
    }

    /// Same triangles in the same order (vertex numbering may differ after welding).
    fn same(a: &Mesh, b: &Mesh) -> bool {
        a.iter_triangles().eq(b.iter_triangles())
    }

    fn read_mm(bytes: &[u8]) -> Result<(Mesh, ImportReport), StlError> {
        read(bytes, Units::Millimetres, Limits::default())
    }

    #[test]
    fn binary_round_trip_welds_the_cube() {
        let bytes = write_binary(&cube(10.0));
        assert_eq!(bytes.len(), 84 + 12 * 50);
        let (mesh, report) = read_mm(&bytes).unwrap();
        assert!(same(&mesh, &cube(10.0)));
        assert_eq!(report.format, Format::Binary);
        assert_eq!((report.triangles, report.vertices), (12, 8));
        assert_eq!(report.bbox.max, Vec3::new(10.0, 10.0, 10.0));
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn ascii_reads_the_same_mesh() {
        let (mesh, report) = read_mm(ascii(&cube(10.0), "cube part").as_bytes()).unwrap();
        assert!(same(&mesh, &cube(10.0)));
        assert_eq!(report.format, Format::Ascii);
    }

    #[test]
    fn ascii_accepts_several_solids_and_upper_case() {
        let one = ascii(&cube(1.0), "a").to_uppercase();
        let text = format!("{one}{}", ascii(&cube(2.0), ""));
        let (mesh, _) = read_mm(text.as_bytes()).unwrap();
        assert_eq!(mesh.triangle_count(), 24);
        assert_eq!(mesh.bbox().max, Vec3::new(2.0, 2.0, 2.0));
    }

    #[test]
    fn inches_are_converted_and_reported() {
        let (mesh, report) =
            read(&write_binary(&cube(1.0)), Units::Inches, Limits::default()).unwrap();
        assert_eq!(mesh.bbox().max, Vec3::new(25.4, 25.4, 25.4));
        assert_eq!(report.bbox.size(), Vec3::new(25.4, 25.4, 25.4));
        assert_eq!(
            report.to_string(),
            "STL (binary, units in file: inch): 12 triangles, 8 vertices; bounding box (0, 0, 0) to \
             (25.4, 25.4, 25.4) mm, size 25.4 x 25.4 x 25.4 mm"
        );
    }

    #[test]
    fn binary_header_starting_with_solid_is_still_binary() {
        let mut bytes = write_binary(&cube(3.0));
        bytes[..5].copy_from_slice(b"solid");
        assert_eq!(read_mm(&bytes).unwrap().1.format, Format::Binary);
    }

    #[test]
    fn trailing_bytes_and_degenerate_triangles_are_warnings() {
        let mesh = Mesh::new(
            vec![
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            vec![[0, 1, 2]],
        )
        .unwrap();
        let mut bytes = write_binary(&mesh);
        bytes.extend_from_slice(&[0, 0, 0]);
        let (_, report) = read_mm(&bytes).unwrap();
        assert_eq!(
            report.warnings,
            vec![
                Warning::TrailingBytes { count: 3 },
                Warning::DegenerateTriangles { count: 1 }
            ]
        );
    }

    #[test]
    fn binary_errors() {
        assert_eq!(read_mm(b"abc"), Err(StlError::TooShort { len: 3 }));
        let mut bytes = write_binary(&cube(1.0));
        bytes.truncate(84 + 50 * 11 + 10);
        assert!(matches!(
            read_mm(&bytes),
            Err(StlError::Truncated { declared: 12, .. })
        ));
        // A huge declared count fails before any allocation.
        let mut huge = vec![0u8; 84];
        huge[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            read_mm(&huge),
            Err(StlError::TooManyTriangles { limit: 20_000_000 })
        );
        let mut nan = write_binary(&cube(1.0));
        nan[84 + 50 * 2 + 12..84 + 50 * 2 + 16].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            read_mm(&nan),
            Err(StlError::NonFiniteBinary { triangle: 2 })
        );
        let empty = write_binary(&cube(1.0))[..84].to_vec();
        let mut empty = empty;
        empty[80..84].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(read_mm(&empty), Err(StlError::Mesh(MeshError::Empty)));
    }

    #[test]
    fn ascii_errors_have_lines() {
        let good = ascii(&cube(1.0), "c");
        let bad = good.replacen("outer loop", "outer lop", 1);
        assert_eq!(
            read_mm(bad.as_bytes()),
            Err(StlError::Syntax {
                line: 3,
                expected: "loop",
                found: "lop".to_owned()
            })
        );
        let bad = good.replacen("vertex 1 0 0", "vertex 1 NaN 0", 1);
        assert!(
            matches!(read_mm(bad.as_bytes()), Err(StlError::BadNumber { text, .. }) if text == "NaN")
        );
        let bad = good.replacen("vertex 1 0 0", "vertex 1 inf 0", 1);
        assert!(matches!(
            read_mm(bad.as_bytes()),
            Err(StlError::BadNumber { .. })
        ));
        let cut = good.get(..good.len() - 30).unwrap();
        assert!(matches!(
            read_mm(cut.as_bytes()),
            Err(StlError::UnexpectedEnd { .. })
        ));
        assert_eq!(
            read_mm("solid x\nendsolid x\n".as_bytes()),
            Err(StlError::Mesh(MeshError::Empty))
        );
        let bad = good.replacen("solid c", "solid c\u{e9}", 1);
        assert_eq!(read_mm(bad.as_bytes()), Err(StlError::NotAscii { line: 1 }));
        let long = format!("solid {}\n", "x".repeat(300));
        assert_eq!(
            read_mm(long.as_bytes()),
            Err(StlError::TokenTooLong {
                line: 1,
                limit: 256
            })
        );
    }

    #[test]
    fn ascii_triangle_limit() {
        let text = ascii(&cube(1.0), "c");
        let limits = Limits {
            max_triangles: 11,
            ..Limits::default()
        };
        assert_eq!(
            read(text.as_bytes(), Units::Millimetres, limits),
            Err(StlError::TooManyTriangles { limit: 11 })
        );
    }

    #[test]
    fn negative_zero_welds_with_zero() {
        let text = "solid z\nfacet normal 0 0 0\nouter loop\nvertex -0 0 0\nvertex 1 0 0\nvertex 0 1 0\n\
                    endloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 1 0\n\
                    vertex 0 0 1\nendloop\nendfacet\nendsolid z\n";
        assert_eq!(read_mm(text.as_bytes()).unwrap().0.vertices().len(), 4);
    }

    /// Never crash (AGENTS.md rule 3): garbage, truncations and bit flips give errors or meshes.
    #[test]
    fn hostile_bytes_never_panic() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let samples = [
            write_binary(&cube(5.0)),
            ascii(&cube(5.0), "c").into_bytes(),
        ];
        for base in &samples {
            for cut in 0..base.len() {
                let _ = read_mm(&base[..cut]);
            }
            for _ in 0..2000 {
                let mut b = base.clone();
                for _ in 0..1 + rnd() % 4 {
                    let i = (rnd() % b.len() as u64) as usize;
                    b[i] = rnd() as u8;
                }
                let _ = read_mm(&b);
            }
        }
        for len in 0..300 {
            let b: Vec<u8> = (0..len).map(|_| rnd() as u8).collect();
            let _ = read_mm(&b);
        }
    }

    /// The ASCII and the small binary seed of the fuzz corpus (`fuzz/seeds/stl`,
    /// docs/workflow.md, "Fuzzing") are the cubes written here; `PATHCRAFT_BLESS=1` rewrites
    /// them.
    #[test]
    fn the_fuzz_seeds_are_current() {
        let seeds = [
            ("cube-ascii.stl", ascii(&cube(10.0), "cube").into_bytes()),
            ("cube-binary.stl", write_binary(&cube(10.0))),
        ];
        for (name, bytes) in seeds {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fuzz/seeds/stl")
                .join(name);
            if std::env::var_os("PATHCRAFT_BLESS").is_some() {
                std::fs::write(&path, &bytes).unwrap();
            }
            assert!(
                std::fs::read(&path).is_ok_and(|b| b == bytes),
                "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
                path.display()
            );
        }
    }
}
