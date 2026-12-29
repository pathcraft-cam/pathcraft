//! SVG import: the outlines of the drawn shapes, in millimetres.
//!
//! Source: W3C, Scalable Vector Graphics (SVG) 1.1 (Second Edition), 2011: §7 coordinate
//! systems (`viewBox`, the `transform` attribute grammar in §7.6), §8 path data (the grammar in
//! §8.3.9, the commands M L H V C S Q T A Z), §9 basic shapes (`rect` with rounded corners,
//! `circle`, `ellipse`, `line`, `polyline`, `polygon`), and Appendix F.6 (elliptical arcs:
//! endpoint to centre parameterisation, out-of-range radii correction). Bézier curves are
//! flattened with Wang's formula for the number of uniform steps that keeps a polynomial curve
//! within a tolerance of its chords (S.-W. Wang, as given in Filip, Magedson, Markot, "Surface
//! algorithms using bounds on derivatives", CAGD 3, 1986).
//!
//! Units are never guessed (architecture §3): the root element must give `width` and `height`
//! in mm, cm or in, and a `viewBox` with the same scale on both axes. Pixel and unit-less sizes
//! are ambiguous (exporters disagree on pixels per inch), so they are errors. The y axis is
//! flipped, so the drawing reads as it does on screen with y up.

use std::fmt;

use pathcraft_geom::Aabb2;
use pathcraft_geom::GeomError;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_mesh::stl::Units;

use crate::drawing::ChainError;
use crate::drawing::Collector;
use crate::drawing::Drawing;
use crate::drawing::Warning;
use crate::dxf::MAX_COORD;

/// Curves that are not circular arcs (Béziers, ellipses, skewed circles) are replaced by chords
/// within this distance (mm).
pub const FLATTEN_TOL: f64 = 0.001;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_nodes: u32,
    /// Element nesting depth. roxmltree parses nesting iteratively since 0.21.2; before that it
    /// recursed per level (about 300 levels overflowed a 2 MiB stack in a debug build). The
    /// limit stays as our own bound on hostile input, checked before the parser runs.
    pub max_depth: usize,
    /// Vertices over all curves, after flattening.
    pub max_vertices: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: 256 << 20,
            max_nodes: 5_000_000,
            max_depth: 64,
            max_vertices: 5_000_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SvgError {
    TooLarge {
        what: &'static str,
        limit: usize,
    },
    /// Not well-formed XML (or a DTD, which is not read).
    Xml {
        line: usize,
        message: String,
    },
    /// The root element is not `svg`.
    NotSvg,
    /// The root `width`/`height`/`viewBox` do not fix the size in physical units.
    Units {
        message: String,
    },
    UnitsMismatch {
        file: Units,
        part: Units,
    },
    /// A malformed attribute (path data, transform, number) at this line.
    Syntax {
        line: usize,
        message: String,
    },
    Unsupported {
        line: usize,
        what: String,
    },
    OutOfRange {
        line: usize,
    },
    Geometry {
        line: usize,
        error: GeomError,
    },
    TooDeep {
        line: usize,
        limit: usize,
    },
    /// No shapes were found.
    Empty,
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SvgError::TooLarge { what, limit } => write!(f, "more than {limit} {what}"),
            SvgError::Xml { line, message } => write!(f, "line {line}: {message}"),
            SvgError::NotSvg => write!(f, "the root element is not <svg>"),
            SvgError::Units { message } => write!(
                f,
                "{message}; set the document size in mm or inches (with a viewBox) and export again"
            ),
            SvgError::UnitsMismatch { file, part } => write!(
                f,
                "the file is sized in {} but the part's units_in_file is {}",
                file.name(),
                part.name()
            ),
            SvgError::Syntax { line, message } => write!(f, "line {line}: {message}"),
            SvgError::Unsupported { line, what } => {
                write!(f, "line {line}: {what} is not supported")
            }
            SvgError::OutOfRange { line } => {
                write!(f, "line {line}: a coordinate beyond {MAX_COORD} mm")
            }
            SvgError::Geometry { line, error } => write!(f, "line {line}: {error}"),
            SvgError::TooDeep { line, limit } => {
                write!(f, "line {line}: elements nested deeper than {limit}")
            }
            SvgError::Empty => write!(f, "the file has no shapes"),
        }
    }
}

impl std::error::Error for SvgError {}

#[derive(Debug, Clone, PartialEq)]
pub struct SvgReport {
    pub units_in_file: Units,
    /// Shapes (elements and subpaths) read.
    pub shapes: usize,
    pub warnings: Vec<Warning>,
}

impl fmt::Display for SvgReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SVG (units in file: {}): {} shapes",
            self.units_in_file.name(),
            self.shapes
        )
    }
}

/// x' = a·x + c·y + e, y' = b·x + d·y + f (the SVG matrix order).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Affine {
    pub(crate) a: f64,
    pub(crate) b: f64,
    pub(crate) c: f64,
    pub(crate) d: f64,
    pub(crate) e: f64,
    pub(crate) f: f64,
}

impl Affine {
    const ID: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.a * p.x + self.c * p.y + self.e,
            self.b * p.x + self.d * p.y + self.f,
        )
    }

    /// `self` after `o`: first `o`, then `self`.
    fn then(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Uniform scale when the linear part is a rotation (or reflection) times a scale.
    fn similarity(&self) -> Option<f64> {
        let s1 = (self.a * self.a + self.b * self.b).sqrt();
        let s2 = (self.c * self.c + self.d * self.d).sqrt();
        let ortho = self.a * self.c + self.b * self.d;
        let tol = 1e-9 * s1.max(s2);
        ((s1 - s2).abs() <= tol && ortho.abs() <= tol * s1.max(s2) && s1 > 0.0).then_some(s1)
    }

    /// The largest stretch of the linear part (its largest singular value).
    fn max_stretch(&self) -> f64 {
        let p = self.a * self.a + self.b * self.b + self.c * self.c + self.d * self.d;
        let q = self.det();
        let disc = (p * p - 4.0 * q * q).max(0.0).sqrt();
        ((p + disc) / 2.0).sqrt()
    }
}

/// A number parser over attribute text with SVG's compact grammar ("1-2", ".5.5", "1e-3").
struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scan<'a> {
    fn new(s: &'a str) -> Self {
        Scan {
            s: s.as_bytes(),
            i: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn skip_sep(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.i += 1;
            self.skip_ws();
        }
    }

    fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.i >= self.s.len()
    }

    fn starts_number(&mut self) -> bool {
        self.skip_ws();
        self.peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.'))
    }

    fn number(&mut self) -> Option<f64> {
        self.skip_ws();
        let start = self.i;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        let mut digits = 0;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
            digits += 1;
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            self.i = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let save = self.i;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            let mut exp = 0;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                exp += 1;
            }
            if exp == 0 {
                self.i = save;
            }
        }
        let text = std::str::from_utf8(self.s.get(start..self.i)?).ok()?;
        let x: f64 = text.parse().ok()?;
        self.skip_sep();
        x.is_finite().then_some(x)
    }

    /// An arc flag: a single `0` or `1`, possibly not separated from what follows.
    fn flag(&mut self) -> Option<bool> {
        self.skip_ws();
        let f = match self.peek()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.i += 1;
        self.skip_sep();
        Some(f)
    }
}

/// One drawing primitive in the element's own coordinates.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Seg {
    Line(Vec2),
    Cubic(Vec2, Vec2, Vec2),
    Quad(Vec2, Vec2),
    Arc {
        rx: f64,
        ry: f64,
        phi: f64,
        large: bool,
        sweep: bool,
        to: Vec2,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct SubPath {
    pub(crate) start: Vec2,
    pub(crate) segs: Vec<Seg>,
    pub(crate) closed: bool,
}

fn syntax(line: usize, message: impl Into<String>) -> SvgError {
    SvgError::Syntax {
        line,
        message: message.into(),
    }
}

/// Parses path data (SVG 1.1 §8.3) into subpaths in the element's coordinates.
pub(crate) fn parse_path(d: &str, line: usize) -> Result<Vec<SubPath>, SvgError> {
    let mut sc = Scan::new(d);
    let mut out: Vec<SubPath> = Vec::new();
    let mut cur = Vec2::ZERO;
    let mut start = Vec2::ZERO;
    let mut cmd: Option<u8> = None;
    // The previous command's last control point, for S and T.
    let mut last_cubic: Option<Vec2> = None;
    let mut last_quad: Option<Vec2> = None;
    let bad = |what: &str| syntax(line, format!("path data: {what}"));
    while !sc.at_end() {
        if let Some(c) = sc.peek().filter(|c| c.is_ascii_alphabetic()) {
            sc.i += 1;
            cmd = Some(c);
            if matches!(c, b'Z' | b'z') {
                if let Some(sp) = out.last_mut() {
                    sp.closed = true;
                }
                cur = start;
                last_cubic = None;
                last_quad = None;
                continue;
            }
        } else if !sc.starts_number() {
            return Err(bad("unexpected character"));
        }
        let Some(c) = cmd else {
            return Err(bad("does not start with a command"));
        };
        if out.is_empty() && !matches!(c, b'M' | b'm') {
            return Err(bad("does not start with a moveto (M)"));
        }
        let rel = c.is_ascii_lowercase();
        let base = if rel { cur } else { Vec2::ZERO };
        let pt = |sc: &mut Scan| -> Result<Vec2, SvgError> {
            let x = sc.number().ok_or_else(|| bad("expected a number"))?;
            let y = sc.number().ok_or_else(|| bad("expected a number"))?;
            Ok(base + Vec2::new(x, y))
        };
        let upper = c.to_ascii_uppercase();
        if upper != b'M' && out.last().is_none_or(|sp| sp.closed) {
            // Drawing after Z (or before any M) continues from the subpath start.
            out.push(SubPath {
                start: cur,
                segs: Vec::new(),
                closed: false,
            });
        }
        let seg = match upper {
            b'M' => {
                let p = pt(&mut sc)?;
                out.push(SubPath {
                    start: p,
                    segs: Vec::new(),
                    closed: false,
                });
                cur = p;
                start = p;
                // Further pairs are implicit line-tos.
                cmd = Some(if rel { b'l' } else { b'L' });
                last_cubic = None;
                last_quad = None;
                continue;
            }
            b'L' => Seg::Line(pt(&mut sc)?),
            b'H' => {
                let x = sc.number().ok_or_else(|| bad("expected a number"))?;
                Seg::Line(Vec2::new(if rel { cur.x + x } else { x }, cur.y))
            }
            b'V' => {
                let y = sc.number().ok_or_else(|| bad("expected a number"))?;
                Seg::Line(Vec2::new(cur.x, if rel { cur.y + y } else { y }))
            }
            b'C' => Seg::Cubic(pt(&mut sc)?, pt(&mut sc)?, pt(&mut sc)?),
            b'S' => {
                let c1 = last_cubic.map_or(cur, |c| cur * 2.0 - c);
                Seg::Cubic(c1, pt(&mut sc)?, pt(&mut sc)?)
            }
            b'Q' => Seg::Quad(pt(&mut sc)?, pt(&mut sc)?),
            b'T' => {
                let c1 = last_quad.map_or(cur, |c| cur * 2.0 - c);
                Seg::Quad(c1, pt(&mut sc)?)
            }
            b'A' => {
                let rx = sc.number().ok_or_else(|| bad("expected an arc radius"))?;
                let ry = sc.number().ok_or_else(|| bad("expected an arc radius"))?;
                let phi = sc.number().ok_or_else(|| bad("expected an arc angle"))?;
                let large = sc.flag().ok_or_else(|| bad("expected an arc flag"))?;
                let sweep = sc.flag().ok_or_else(|| bad("expected an arc flag"))?;
                Seg::Arc {
                    rx,
                    ry,
                    phi,
                    large,
                    sweep,
                    to: pt(&mut sc)?,
                }
            }
            other => {
                return Err(bad(&format!("unknown command `{}`", other as char)));
            }
        };
        let (end, lc, lq) = match seg {
            Seg::Line(p) => (p, None, None),
            Seg::Cubic(_, c2, p) => (p, Some(c2), None),
            Seg::Quad(c1, p) => (p, None, Some(c1)),
            Seg::Arc { to, .. } => (to, None, None),
        };
        if let Some(sp) = out.last_mut() {
            sp.segs.push(seg);
        }
        cur = end;
        last_cubic = lc;
        last_quad = lq;
    }
    Ok(out)
}

/// Parses a `transform` attribute (SVG 1.1 §7.6) into one matrix.
fn parse_transform(t: &str, line: usize) -> Result<Affine, SvgError> {
    let mut sc = Scan::new(t);
    let mut out = Affine::ID;
    let bad = |what: &str| syntax(line, format!("transform: {what}"));
    while !sc.at_end() {
        let name_start = sc.i;
        while sc.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            sc.i += 1;
        }
        let name =
            sc.s.get(name_start..sc.i)
                .and_then(|n| std::str::from_utf8(n).ok())
                .unwrap_or("");
        sc.skip_ws();
        if sc.peek() != Some(b'(') {
            return Err(bad("expected `(`"));
        }
        sc.i += 1;
        let mut args = Vec::new();
        while sc.starts_number() {
            args.push(sc.number().ok_or_else(|| bad("bad number"))?);
            if args.len() > 6 {
                return Err(bad("too many arguments"));
            }
        }
        sc.skip_ws();
        if sc.peek() != Some(b')') {
            return Err(bad("expected `)`"));
        }
        sc.i += 1;
        sc.skip_sep();
        let m1 = match (name, args.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => Affine { a, b, c, d, e, f },
            ("translate", &[x]) => Affine { e: x, ..Affine::ID },
            ("translate", &[x, y]) => Affine {
                e: x,
                f: y,
                ..Affine::ID
            },
            ("scale", &[s]) => Affine {
                a: s,
                d: s,
                ..Affine::ID
            },
            ("scale", &[sx, sy]) => Affine {
                a: sx,
                d: sy,
                ..Affine::ID
            },
            ("rotate", &[deg]) => rotation(deg),
            ("rotate", &[deg, cx, cy]) => {
                let to = Affine {
                    e: cx,
                    f: cy,
                    ..Affine::ID
                };
                let back = Affine {
                    e: -cx,
                    f: -cy,
                    ..Affine::ID
                };
                to.then(&rotation(deg)).then(&back)
            }
            ("skewX", &[deg]) => Affine {
                c: m::tan(m::deg_to_rad(deg)),
                ..Affine::ID
            },
            ("skewY", &[deg]) => Affine {
                b: m::tan(m::deg_to_rad(deg)),
                ..Affine::ID
            },
            _ => return Err(bad(&format!("`{name}` with {} arguments", args.len()))),
        };
        out = out.then(&m1);
    }
    Ok(out)
}

fn rotation(deg: f64) -> Affine {
    let (s, c) = m::sin_cos_deg(deg);
    Affine {
        a: c,
        b: s,
        c: -s,
        d: c,
        ..Affine::ID
    }
}

/// A length attribute in user units; `None` when absent.
fn user_len(node: &roxmltree::Node, name: &str, line: usize) -> Result<Option<f64>, SvgError> {
    let Some(v) = node.attribute(name) else {
        return Ok(None);
    };
    let mut sc = Scan::new(v);
    let x = sc
        .number()
        .ok_or_else(|| syntax(line, format!("`{name}` is not a number")))?;
    if !sc.at_end() {
        // Units on shape attributes (other than plain user units) would need CSS resolution.
        return Err(SvgError::Unsupported {
            line,
            what: format!("`{name}=\"{v}\"` (a unit on a shape attribute)"),
        });
    }
    Ok(Some(x))
}

fn len_or_zero(node: &roxmltree::Node, name: &str, line: usize) -> Result<f64, SvgError> {
    Ok(user_len(node, name, line)?.unwrap_or(0.0))
}

/// The root size in mm and the unit family it was given in.
fn root_size(v: &str, what: &str) -> Result<(f64, Units), SvgError> {
    let mut sc = Scan::new(v);
    let units_err = |m: String| SvgError::Units { message: m };
    let x = sc
        .number()
        .ok_or_else(|| units_err(format!("the root {what} `{v}` is not a length")))?;
    let unit = std::str::from_utf8(sc.s.get(sc.i..).unwrap_or(&[]))
        .unwrap_or("")
        .trim();
    let (mm, family) = match unit {
        "mm" => (x, Units::Millimetres),
        "cm" => (x * 10.0, Units::Millimetres),
        "in" => (x * 25.4, Units::Inches),
        "" | "px" => {
            return Err(units_err(format!(
                "the root {what} `{v}` is in pixels, whose size in mm depends on the program that wrote the file"
            )));
        }
        other => {
            return Err(units_err(format!(
                "the root {what} `{v}` uses the unit `{other}`"
            )));
        }
    };
    if !(mm > 0.0 && mm.is_finite()) {
        return Err(units_err(format!("the root {what} `{v}` is not positive")));
    }
    Ok((mm, family))
}

/// Elements that are never drawn themselves; their shapes are ignored with a warning.
const NOT_RENDERED: &[&str] = &["defs", "symbol", "clipPath", "mask", "marker", "pattern"];
/// Elements without outlines; ignored without a warning.
const NO_GEOMETRY: &[&str] = &[
    "title",
    "desc",
    "metadata",
    "style",
    "script",
    "linearGradient",
    "radialGradient",
    "filter",
];
/// Drawn, but not as outlines a cutter can follow; ignored with a warning.
const NOT_OUTLINES: &[&str] = &["text", "image", "foreignObject"];
const SHAPES: &[&str] = &[
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

fn hidden(node: &roxmltree::Node) -> bool {
    if node.attribute("display").map(str::trim) == Some("none") {
        return true;
    }
    node.attribute("style").is_some_and(|s| {
        s.split(';').any(|decl| {
            let mut kv = decl.splitn(2, ':');
            kv.next().map(str::trim) == Some("display") && kv.next().map(str::trim) == Some("none")
        })
    })
}

fn has_svg_shapes(node: &roxmltree::Node) -> bool {
    node.descendants().any(|d| {
        d.is_element()
            && d.tag_name().namespace() == Some(SVG_NS)
            && SHAPES.contains(&d.tag_name().name())
    })
}

pub(crate) struct Reader {
    pub(crate) c: Collector,
    /// Kind → (count, first line) of elements ignored with a warning.
    ignored: std::collections::BTreeMap<String, (usize, usize)>,
    pub(crate) flattened: usize,
}

impl Reader {
    /// A reader whose curves may have at most `max_vertices` vertices in all.
    pub(crate) fn new(max_vertices: usize) -> Self {
        Reader {
            c: Collector::new(max_vertices),
            ignored: std::collections::BTreeMap::new(),
            flattened: 0,
        }
    }

    fn ignore(&mut self, what: &str, line: usize) {
        let e = self.ignored.entry(what.to_owned()).or_insert((0, line));
        e.0 += 1;
    }

    fn point(&self, t: &Affine, p: Vec2, line: usize) -> Result<Vec2, SvgError> {
        let q = t.apply(p);
        if !(q.x.abs() <= MAX_COORD && q.y.abs() <= MAX_COORD) {
            return Err(SvgError::OutOfRange { line });
        }
        Ok(q)
    }

    fn count(&mut self, n: usize) -> Result<(), SvgError> {
        self.c.count(n).map_err(|limit| SvgError::TooLarge {
            what: "vertices",
            limit,
        })
    }

    /// Steps for a chord approximation within [`FLATTEN_TOL`], bounded by the vertex limit.
    fn steps(&mut self, n: f64) -> Result<usize, SvgError> {
        let n = n.ceil().max(1.0);
        if n.is_nan() || n > 1e7 {
            return Err(SvgError::TooLarge {
                what: "vertices",
                limit: 10_000_000,
            });
        }
        let n = n as usize;
        self.count(n)?;
        Ok(n)
    }

    /// Appends one segment, transformed, to `vs` (whose last vertex is the segment start).
    fn segment(
        &mut self,
        t: &Affine,
        from: Vec2,
        seg: &Seg,
        vs: &mut Vec<Vertex>,
        line: usize,
    ) -> Result<(), SvgError> {
        match *seg {
            Seg::Line(p) => {
                self.count(1)?;
                vs.push(Vertex::line(self.point(t, p, line)?));
            }
            Seg::Cubic(c1, c2, p) => {
                let [q0, q1, q2, q3] = [from, c1, c2, p].map(|x| t.apply(x));
                let m = (q0 - q1 * 2.0 + q2)
                    .length()
                    .max((q1 - q2 * 2.0 + q3).length());
                let n = self.steps((0.75 * m / FLATTEN_TOL).sqrt())?;
                self.flattened += 1;
                for k in 1..=n {
                    let s = k as f64 / n as f64;
                    let u = 1.0 - s;
                    let q = if k == n {
                        q3
                    } else {
                        q0 * (u * u * u)
                            + q1 * (3.0 * u * u * s)
                            + q2 * (3.0 * u * s * s)
                            + q3 * (s * s * s)
                    };
                    vs.push(Vertex::line(self.check(q, line)?));
                }
            }
            Seg::Quad(c1, p) => {
                let [q0, q1, q2] = [from, c1, p].map(|x| t.apply(x));
                let n = self.steps((0.25 * (q0 - q1 * 2.0 + q2).length() / FLATTEN_TOL).sqrt())?;
                self.flattened += 1;
                for k in 1..=n {
                    let s = k as f64 / n as f64;
                    let u = 1.0 - s;
                    let q = if k == n {
                        q2
                    } else {
                        q0 * (u * u) + q1 * (2.0 * u * s) + q2 * (s * s)
                    };
                    vs.push(Vertex::line(self.check(q, line)?));
                }
            }
            Seg::Arc {
                rx,
                ry,
                phi,
                large,
                sweep,
                to,
            } => self.arc(t, from, rx, ry, phi, large, sweep, to, vs, line)?,
        }
        Ok(())
    }

    fn check(&self, q: Vec2, line: usize) -> Result<Vec2, SvgError> {
        if !(q.x.abs() <= MAX_COORD && q.y.abs() <= MAX_COORD) {
            return Err(SvgError::OutOfRange { line });
        }
        Ok(q)
    }

    /// An elliptical arc (SVG 1.1 Appendix F.6.5 and F.6.6): a circular arc in the output when
    /// it is circular after the transform, else chords within [`FLATTEN_TOL`].
    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        t: &Affine,
        p1: Vec2,
        rx: f64,
        ry: f64,
        phi_deg: f64,
        large: bool,
        sweep: bool,
        p2: Vec2,
        vs: &mut Vec<Vertex>,
        line: usize,
    ) -> Result<(), SvgError> {
        if p1 == p2 {
            return Ok(()); // F.6.2: an arc to the current point is omitted.
        }
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx == 0.0 || ry == 0.0 {
            self.count(1)?;
            vs.push(Vertex::line(self.point(t, p2, line)?));
            return Ok(());
        }
        let (sp, cp) = m::sin_cos_deg(phi_deg);
        let h = (p1 - p2) * 0.5;
        let x1 = cp * h.x + sp * h.y;
        let y1 = -sp * h.x + cp * h.y;
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            let s = lambda.sqrt();
            rx *= s;
            ry *= s;
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut coef = if den > 0.0 {
            (num / den).max(0.0).sqrt()
        } else {
            0.0
        };
        if large == sweep {
            coef = -coef;
        }
        let cxp = coef * rx * y1 / ry;
        let cyp = -coef * ry * x1 / rx;
        let mid = (p1 + p2) * 0.5;
        let center = Vec2::new(cp * cxp - sp * cyp + mid.x, sp * cxp + cp * cyp + mid.y);
        let ang = |ux: f64, uy: f64| m::atan2(uy, ux);
        let theta1 = ang((x1 - cxp) / rx, (y1 - cyp) / ry);
        let theta2 = ang((-x1 - cxp) / rx, (-y1 - cyp) / ry);
        let mut dtheta = theta2 - theta1;
        let turn = 2.0 * m::PI;
        if sweep && dtheta < 0.0 {
            dtheta += turn;
        } else if !sweep && dtheta > 0.0 {
            dtheta -= turn;
        }
        // A point of the ellipse at parameter θ, in the element's coordinates.
        let at = |th: f64| {
            let (s, c) = (m::sin(th), m::cos(th));
            center + Vec2::new(cp * rx * c - sp * ry * s, sp * rx * c + cp * ry * s)
        };
        let circular = (rx - ry).abs() <= 1e-12 * rx.max(ry);
        if let (true, Some(_)) = (circular, t.similarity()) {
            // At most a half turn per segment keeps every bulge at or below 1.
            let n = if dtheta.abs() > m::PI { 2 } else { 1 };
            self.count(n)?;
            let step = dtheta / n as f64;
            // The transform's orientation decides the turning direction in the output.
            let out_sweep = if t.det() < 0.0 { -step } else { step };
            let bulge = m::tan(out_sweep / 4.0);
            if let Some(last) = vs.last_mut() {
                last.bulge = bulge;
            }
            for k in 1..=n {
                let q = if k == n {
                    p2
                } else {
                    at(theta1 + step * k as f64)
                };
                let b = if k < n { bulge } else { 0.0 };
                vs.push(Vertex::arc(self.point(t, q, line)?, b));
            }
            return Ok(());
        }
        let r = rx.max(ry) * t.max_stretch();
        let step = if FLATTEN_TOL >= r {
            m::PI / 2.0
        } else {
            (2.0 * m::acos(1.0 - FLATTEN_TOL / r)).min(m::PI / 2.0)
        };
        let n = self.steps(dtheta.abs() / step)?;
        self.flattened += 1;
        for k in 1..=n {
            let q = if k == n {
                p2
            } else {
                at(theta1 + dtheta * (k as f64 / n as f64))
            };
            vs.push(Vertex::line(self.point(t, q, line)?));
        }
        Ok(())
    }

    pub(crate) fn subpaths(
        &mut self,
        t: &Affine,
        sps: &[SubPath],
        line: usize,
    ) -> Result<(), SvgError> {
        for sp in sps {
            self.count(1)?;
            let mut vs = vec![Vertex::line(self.point(t, sp.start, line)?)];
            let mut cur = sp.start;
            for seg in &sp.segs {
                self.segment(t, cur, seg, &mut vs, line)?;
                cur = match *seg {
                    Seg::Line(p) | Seg::Cubic(_, _, p) | Seg::Quad(_, p) => p,
                    Seg::Arc { to, .. } => to,
                };
            }
            // A closed subpath that ends on its start drops the copy: the vertex before it
            // already carries the bulge of the segment into it. Otherwise the closing segment
            // is the implied line back to the start.
            if sp.closed
                && vs.len() > 2
                && let (Some(first), Some(last)) = (vs.first(), vs.last())
                && (last.p - first.p).length() < crate::drawing::CHAIN_TOL
            {
                vs.pop();
            }
            if vs.len() >= 2 || sp.closed {
                self.c.push(vs, sp.closed, line);
            }
        }
        Ok(())
    }

    fn shape(&mut self, node: &roxmltree::Node, t: &Affine, line: usize) -> Result<(), SvgError> {
        let name = node.tag_name().name();
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let sps: Vec<SubPath> = match name {
            "path" => parse_path(node.attribute("d").unwrap_or(""), line)?,
            "line" => vec![SubPath {
                start: v(
                    len_or_zero(node, "x1", line)?,
                    len_or_zero(node, "y1", line)?,
                ),
                segs: vec![Seg::Line(v(
                    len_or_zero(node, "x2", line)?,
                    len_or_zero(node, "y2", line)?,
                ))],
                closed: false,
            }],
            "polyline" | "polygon" => {
                let mut sc = Scan::new(node.attribute("points").unwrap_or(""));
                let mut pts = Vec::new();
                while !sc.at_end() {
                    let x = sc.number();
                    let y = sc.number();
                    match (x, y) {
                        (Some(x), Some(y)) => pts.push(v(x, y)),
                        _ => return Err(syntax(line, "points: expected pairs of numbers")),
                    }
                }
                let Some((&first, rest)) = pts.split_first() else {
                    self.ignore(&format!("empty <{name}>"), line);
                    return Ok(());
                };
                vec![SubPath {
                    start: first,
                    segs: rest.iter().map(|&p| Seg::Line(p)).collect(),
                    closed: name == "polygon",
                }]
            }
            "circle" | "ellipse" => {
                let (cx, cy) = (
                    len_or_zero(node, "cx", line)?,
                    len_or_zero(node, "cy", line)?,
                );
                let (rx, ry) = if name == "circle" {
                    let r = len_or_zero(node, "r", line)?;
                    (r, r)
                } else {
                    (
                        len_or_zero(node, "rx", line)?,
                        len_or_zero(node, "ry", line)?,
                    )
                };
                if rx < 0.0 || ry < 0.0 {
                    return Err(syntax(line, format!("<{name}> with a negative radius")));
                }
                if rx == 0.0 || ry == 0.0 {
                    self.ignore(&format!("<{name}> of radius 0"), line);
                    return Ok(());
                }
                let arc = |to: Vec2| Seg::Arc {
                    rx,
                    ry,
                    phi: 0.0,
                    large: false,
                    sweep: true,
                    to,
                };
                vec![SubPath {
                    start: v(cx + rx, cy),
                    segs: vec![arc(v(cx - rx, cy)), arc(v(cx + rx, cy))],
                    closed: true,
                }]
            }
            "rect" => {
                let (x, y) = (len_or_zero(node, "x", line)?, len_or_zero(node, "y", line)?);
                let (w, h) = (
                    len_or_zero(node, "width", line)?,
                    len_or_zero(node, "height", line)?,
                );
                if w < 0.0 || h < 0.0 {
                    return Err(syntax(line, "<rect> with a negative size"));
                }
                if w == 0.0 || h == 0.0 {
                    self.ignore("<rect> of size 0", line);
                    return Ok(());
                }
                let (rx0, ry0) = (user_len(node, "rx", line)?, user_len(node, "ry", line)?);
                let (rx, ry) = match (rx0, ry0) {
                    (None, None) => (0.0, 0.0),
                    (Some(r), None) | (None, Some(r)) => (r, r),
                    (Some(a), Some(b)) => (a, b),
                };
                if rx < 0.0 || ry < 0.0 {
                    return Err(syntax(line, "<rect> with a negative corner radius"));
                }
                let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
                vec![rect_path(x, y, w, h, rx, ry)]
            }
            _ => return Ok(()),
        };
        self.subpaths(t, &sps, line)
    }
}

/// A rectangle with optional rounded corners, clockwise in SVG's y-down view (§9.2).
fn rect_path(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> SubPath {
    let v = Vec2::new;
    if rx == 0.0 || ry == 0.0 {
        return SubPath {
            start: v(x, y),
            segs: vec![
                Seg::Line(v(x + w, y)),
                Seg::Line(v(x + w, y + h)),
                Seg::Line(v(x, y + h)),
            ],
            closed: true,
        };
    }
    let arc = |to: Vec2| Seg::Arc {
        rx,
        ry,
        phi: 0.0,
        large: false,
        sweep: true,
        to,
    };
    SubPath {
        start: v(x + rx, y),
        segs: vec![
            Seg::Line(v(x + w - rx, y)),
            arc(v(x + w, y + ry)),
            Seg::Line(v(x + w, y + h - ry)),
            arc(v(x + w - rx, y + h)),
            Seg::Line(v(x + rx, y + h)),
            arc(v(x, y + h - ry)),
            Seg::Line(v(x, y + ry)),
            arc(v(x + rx, y)),
        ],
        closed: true,
    }
}

/// The line where element nesting first exceeds `limit`, found by a linear scan of the markup
/// before the XML parser sees it. Comments, processing instructions, CDATA sections
/// and quoted attribute values are skipped as XML defines them, so the count never undercounts
/// what the parser would nest.
pub(crate) fn too_deep(text: &[u8], limit: usize) -> Option<usize> {
    let find = |from: usize, pat: &[u8]| -> usize {
        text.get(from..)
            .and_then(|rest| rest.windows(pat.len()).position(|w| w == pat))
            .map_or(text.len(), |k| from + k + pat.len())
    };
    let mut depth = 0usize;
    let mut i = 0;
    while i < text.len() {
        if text.get(i) != Some(&b'<') {
            i += 1;
            continue;
        }
        let rest = text.get(i..).unwrap_or(&[]);
        if rest.starts_with(b"<!--") {
            i = find(i + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = find(i + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = find(i + 2, b"?>");
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            i = find(i + 2, b">");
        } else if rest.starts_with(b"<!") {
            i = find(i + 2, b">");
        } else {
            // A start tag: skip to its `>` outside quotes; `/>` closes it at once.
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            let mut self_closing = false;
            while let Some(&c) = text.get(j) {
                match (quote, c) {
                    (Some(q), _) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(c),
                    (None, b'>') => {
                        self_closing = text.get(j.wrapping_sub(1)) == Some(&b'/');
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            if !self_closing {
                depth += 1;
                if depth > limit {
                    let line = text
                        .get(..i)
                        .map_or(1, |b| b.iter().filter(|&&c| c == b'\n').count() + 1);
                    return Some(line);
                }
            }
            i = j + 1;
        }
    }
    None
}

/// Reads an SVG file. `units_in_file` is what the job states; the file's size unit must agree
/// (mm or cm with millimetres, in with inches).
pub fn read(
    bytes: &[u8],
    units_in_file: Units,
    limits: Limits,
) -> Result<(Drawing, SvgReport), SvgError> {
    if bytes.len() > limits.max_bytes {
        return Err(SvgError::TooLarge {
            what: "bytes",
            limit: limits.max_bytes,
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|e| SvgError::Xml {
        line: bytes
            .get(..e.valid_up_to())
            .map_or(1, |b| b.iter().filter(|&&c| c == b'\n').count() + 1),
        message: "the file is not UTF-8".to_owned(),
    })?;
    // +1: the root <svg> itself is a level.
    if let Some(line) = too_deep(bytes, limits.max_depth.saturating_add(1)) {
        return Err(SvgError::TooDeep {
            line,
            limit: limits.max_depth,
        });
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: limits.max_nodes,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| SvgError::Xml {
        line: e.pos().row as usize,
        message: e.to_string(),
    })?;
    let line_of = |n: &roxmltree::Node| doc.text_pos_at(n.range().start).row as usize;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(SvgError::NotSvg);
    }
    let units_err = |m: &str| SvgError::Units {
        message: m.to_owned(),
    };
    let (w_mm, wu) = root_size(
        root.attribute("width")
            .ok_or_else(|| units_err("the root <svg> has no width"))?,
        "width",
    )?;
    let (h_mm, hu) = root_size(
        root.attribute("height")
            .ok_or_else(|| units_err("the root <svg> has no height"))?,
        "height",
    )?;
    if wu != hu {
        return Err(units_err("the root width and height use different units"));
    }
    if wu != units_in_file {
        return Err(SvgError::UnitsMismatch {
            file: wu,
            part: units_in_file,
        });
    }
    let vb = root
        .attribute("viewBox")
        .ok_or_else(|| units_err("the root <svg> has no viewBox, so its user units are pixels"))?;
    let mut sc = Scan::new(vb);
    let mut vbn = [0.0; 4];
    for x in &mut vbn {
        *x = sc
            .number()
            .ok_or_else(|| units_err(&format!("viewBox `{vb}` is not four numbers")))?;
    }
    let [vx, vy, vw, vh] = vbn;
    if !(vw > 0.0 && vh > 0.0) || !sc.at_end() {
        return Err(units_err(&format!("viewBox `{vb}` is not a positive size")));
    }
    let (sx, sy) = (w_mm / vw, h_mm / vh);
    if (sx - sy).abs() > 1e-6 * sx.max(sy) {
        return Err(units_err(&format!(
            "the size {w_mm} x {h_mm} mm and the viewBox {vw} x {vh} scale x and y differently"
        )));
    }
    // User units to mm, y up, origin at the bottom left of the viewBox.
    let base = Affine {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: -sx,
        e: -vx * sx,
        f: (vy + vh) * sx,
    };

    // The page (M2m.13): the viewBox in mm, its bottom left corner the origin (`base`).
    let page = Aabb2 {
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(w_mm, h_mm),
    };
    let mut r = Reader::new(limits.max_vertices);
    // Depth-first in document order, with an explicit stack (no recursion on hostile nesting).
    let mut stack: Vec<(roxmltree::Node, Affine, usize)> = Vec::new();
    let root_t = match root.attribute("transform") {
        Some(t) => base.then(&parse_transform(t, line_of(&root))?),
        None => base,
    };
    for ch in root.children().collect::<Vec<_>>().into_iter().rev() {
        stack.push((ch, root_t, 1));
    }
    while let Some((node, parent_t, depth)) = stack.pop() {
        if !node.is_element() {
            continue;
        }
        let line = line_of(&node);
        if depth > limits.max_depth {
            return Err(SvgError::TooDeep {
                line,
                limit: limits.max_depth,
            });
        }
        let name = node.tag_name().name();
        if node.tag_name().namespace() != Some(SVG_NS) {
            // Editor data (sodipodi:namedview, …); only a warning when it hides SVG shapes.
            if has_svg_shapes(&node) {
                r.ignore(&format!("<{name}> from another XML namespace"), line);
            }
            continue;
        }
        if hidden(&node) {
            r.ignore("hidden (display: none) element", line);
            continue;
        }
        if NO_GEOMETRY.contains(&name) {
            continue;
        }
        if NOT_RENDERED.contains(&name) {
            if has_svg_shapes(&node) {
                r.ignore(&format!("<{name}> (not drawn)"), line);
            }
            continue;
        }
        if NOT_OUTLINES.contains(&name) {
            r.ignore(&format!("<{name}>"), line);
            continue;
        }
        let t = match node.attribute("transform") {
            Some(s) => parent_t.then(&parse_transform(s, line)?),
            None => parent_t,
        };
        match name {
            "g" | "a" => {
                for ch in node.children().collect::<Vec<_>>().into_iter().rev() {
                    stack.push((ch, t, depth + 1));
                }
            }
            _ if SHAPES.contains(&name) => r.shape(&node, &t, line)?,
            _ => {
                return Err(SvgError::Unsupported {
                    line,
                    what: format!("the element <{name}>"),
                });
            }
        }
    }

    let mut extra = Vec::new();
    for (what, (count, line)) in &r.ignored {
        extra.push(Warning {
            line: Some(*line),
            message: format!("{count} {what} ignored"),
        });
    }
    if r.flattened > 0 {
        extra.push(Warning {
            line: None,
            message: format!(
                "{} curves (Béziers, ellipses or skewed arcs) replaced by lines within {FLATTEN_TOL} mm",
                r.flattened
            ),
        });
    }
    if r.c.curves == 0 {
        return Err(SvgError::Empty);
    }
    let shapes = r.c.curves;
    r.c.warnings.extend(extra);
    let (mut drawing, warnings) =
        r.c.finish()
            .map_err(|ChainError { line, error }| SvgError::Geometry { line, error })?;
    drawing.page = Some(page);
    Ok((
        drawing,
        SvgReport {
            units_in_file: wu,
            shapes,
            warnings,
        },
    ))
}
