//! SVG import: shapes, path data, transforms, units, ignored content, errors and hostile input.

use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_import::Drawing;
use pathcraft_import::svg::FLATTEN_TOL;
use pathcraft_import::svg::Limits;
use pathcraft_import::svg::SvgError;
use pathcraft_import::svg::SvgReport;
use pathcraft_import::svg::read;
use pathcraft_mesh::stl::Units;

const MM: Units = Units::Millimetres;

/// A 100 x 100 mm document with a matching viewBox around `body`.
fn svg(body: &str) -> String {
    sized("100mm", "100mm", "0 0 100 100", body)
}

fn sized(w: &str, h: &str, vb: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"{vb}\">\n{body}\n</svg>\n"
    )
}

fn ok(text: &str) -> (Drawing, SvgReport) {
    match read(text.as_bytes(), MM, Limits::default()) {
        Ok(r) => r,
        Err(e) => panic!("unexpected error: {e}\n{text}"),
    }
}

fn err(text: &str) -> SvgError {
    match read(text.as_bytes(), MM, Limits::default()) {
        Ok(r) => panic!("expected an error, got {r:?}"),
        Err(e) => e,
    }
}

fn area(d: &Drawing, i: usize) -> f64 {
    d.loops[i].polyline.signed_area().unwrap().abs()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn flattened(r: &SvgReport) -> bool {
    r.warnings
        .iter()
        .any(|w| w.message.contains("replaced by lines"))
}

#[test]
fn rectangles_flip_y_and_round_corners() {
    let (d, r) = ok(&svg(r#"<rect x="0" y="0" width="10" height="20"/>"#));
    assert_eq!((d.loops.len(), r.shapes), (1, 1));
    assert!(near(area(&d, 0), 200.0, 1e-12));
    // y is flipped: the rectangle at the top of the viewBox sits at the top in y-up mm.
    let b = d.bbox().unwrap();
    assert_eq!(
        (b.min, b.max),
        (Vec2::new(0.0, 80.0), Vec2::new(10.0, 100.0))
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // Rounded corners are exact circular arcs: area w·h − (4 − π)·r².
    let (d, r) = ok(&svg(
        r#"<rect x="10" y="10" width="40" height="20" rx="5"/>"#,
    ));
    assert!(near(area(&d, 0), 800.0 - (4.0 - m::PI) * 25.0, 1e-9));
    assert!(!flattened(&r));
    // Elliptical corners are flattened.
    let (d, r) = ok(&svg(r#"<rect width="40" height="20" rx="8" ry="4"/>"#));
    assert!(near(area(&d, 0), 800.0 - (4.0 - m::PI) * 32.0, 0.05));
    assert!(flattened(&r));
}

#[test]
fn circles_are_exact_and_ellipses_flattened() {
    let (d, r) = ok(&svg(r#"<circle cx="50" cy="50" r="5"/>"#));
    assert!(near(area(&d, 0), 25.0 * m::PI, 1e-9));
    assert!(!flattened(&r));
    let (d, r) = ok(&svg(r#"<ellipse cx="50" cy="50" rx="20" ry="10"/>"#));
    let a = area(&d, 0);
    // Inscribed chords lose at most perimeter × tolerance of area.
    assert!(
        a < 200.0 * m::PI && a > 200.0 * m::PI - 100.0 * FLATTEN_TOL,
        "{a}"
    );
    assert!(flattened(&r));
    // A circle scaled non-uniformly is an ellipse.
    let (d, _) = ok(&svg(
        r#"<circle cx="10" cy="10" r="5" transform="scale(2,1)"/>"#,
    ));
    let b = d.bbox().unwrap();
    assert!(near(b.size().x, 20.0, 1e-9) && near(b.size().y, 10.0, 1e-9));
    assert!(near(area(&d, 0), 50.0 * m::PI, 0.1));
}

#[test]
fn path_commands_absolute_relative_and_compact() {
    // An L-shaped outline: a 20 x 5 bar with a 5 x 5 tab on its right end = 125.
    for d in [
        "M 0 0 L 10 0 H 20 V 10 h -5 v -5 L 0 5 Z",
        "m0,0l10,0h10v10h-5v-5L0,5z",
        "M0 0 10 0 20 0 20 10 15 10 15 5 0 5Z", // implicit line-tos after M
    ] {
        let (dr, _) = ok(&svg(&format!(r#"<path d="{d}"/>"#)));
        assert!(near(area(&dr, 0), 125.0, 1e-9), "{d}: {}", area(&dr, 0));
    }
    // Numbers without separators: "10-5" is two numbers, ".5.5" too.
    let (d, _) = ok(&svg(r#"<path d="M10-5L.5.5"/>"#));
    let v = d.curves[0].polyline.vertices();
    assert_eq!(v[0].p, Vec2::new(10.0, 105.0));
    assert_eq!(v[1].p, Vec2::new(0.5, 99.5));
    // Two subpaths; drawing after Z starts at the first subpath's start.
    let (d, _) = ok(&svg(r#"<path d="M0 0h10v10h-10z m20 0h10v10h-10z"/>"#));
    assert_eq!(d.loops.len(), 2);
    let (d, _) = ok(&svg(r#"<path d="M0 0h10v10z l0 20"/>"#));
    assert_eq!((d.loops.len(), d.curves.len()), (1, 1));
    assert_eq!(d.curves[0].polyline.vertices()[0].p, Vec2::new(0.0, 100.0));
}

#[test]
fn arcs_follow_the_flags() {
    // A full circle of radius 10 from two half arcs.
    let (d, r) = ok(&svg(
        r#"<path d="M 60 50 A 10 10 0 0 1 40 50 A 10 10 0 0 1 60 50 Z"/>"#,
    ));
    assert!(near(area(&d, 0), 100.0 * m::PI, 1e-9));
    assert!(!flattened(&r));
    // Radius 10, chord 10: the four flag combinations give two arc lengths.
    let small = 10.0 * (m::PI / 3.0);
    let large = 10.0 * (2.0 * m::PI - m::PI / 3.0);
    for (flags, len) in [
        ("0 0", small),
        ("0 1", small),
        ("1 0", large),
        ("1 1", large),
    ] {
        let (d, _) = ok(&svg(&format!(
            r#"<path d="M 40 50 A 10 10 0 {flags} 50 50"/>"#
        )));
        let l = d.curves[0].polyline.length();
        assert!(near(l, len, 1e-9), "{flags}: {l}");
    }
    // Flags written without separators: large 1, sweep 1, then the relative end (20, 0).
    let (d, _) = ok(&svg(r#"<path d="M40 50a10 10 0 1120 0"/>"#));
    assert!(near(d.curves[0].polyline.length(), 10.0 * m::PI, 1e-9));
    // Radii too small are scaled up to reach (F.6.6): a half circle on the chord.
    let (d, _) = ok(&svg(r#"<path d="M 40 50 A 1 1 0 0 1 60 50"/>"#));
    assert!(near(d.curves[0].polyline.length(), 10.0 * m::PI, 1e-9));
    // Zero radius is a straight line.
    let (d, _) = ok(&svg(r#"<path d="M 40 50 A 0 5 0 0 1 60 50"/>"#));
    assert_eq!(d.curves[0].polyline.length(), 20.0);
}

#[test]
fn beziers_stay_within_the_tolerance() {
    let (d, r) = ok(&svg(r#"<path d="M 0 50 C 0 0 100 0 100 50"/>"#));
    assert!(flattened(&r));
    let pts = d.curves[0].polyline.vertices();
    // Every chord midpoint is within the tolerance of the exact curve (sampled densely).
    let exact = |s: f64| {
        let u = 1.0 - s;
        let p = |a: f64, b: f64, c: f64, e: f64| {
            u * u * u * a + 3.0 * u * u * s * b + 3.0 * u * s * s * c + s * s * s * e
        };
        Vec2::new(p(0.0, 0.0, 100.0, 100.0), 100.0 - p(50.0, 0.0, 0.0, 50.0))
    };
    // The exact curve as a dense polyline (its own chord error is below 1e-6 mm).
    let samples: Vec<Vec2> = (0..=20_000).map(|k| exact(k as f64 / 20_000.0)).collect();
    let seg_dist = |p: Vec2, a: Vec2, b: Vec2| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
        (p - (a + ab * t)).length()
    };
    for w in pts.windows(2) {
        let mid = (w[0].p + w[1].p) * 0.5;
        let dist = samples
            .windows(2)
            .map(|s| seg_dist(mid, s[0], s[1]))
            .fold(f64::MAX, f64::min);
        assert!(dist <= FLATTEN_TOL + 1e-6, "{dist}");
    }
    assert_eq!(pts.last().unwrap().p, Vec2::new(100.0, 50.0));
    // S and T reflect the previous control point; Q and T flatten too.
    let (d, _) = ok(&svg(r#"<path d="M0 0 Q 10 10 20 0 T 40 0"/>"#));
    let b = d.bbox().unwrap();
    // The peaks are flattened, so they are found within the flattening tolerance.
    assert!(
        near(b.min.y, 95.0, FLATTEN_TOL) && near(b.max.y, 105.0, FLATTEN_TOL),
        "{b:?}"
    );
    let (d, _) = ok(&svg(
        r#"<path d="M0 50 C 0 40 10 40 10 50 S 20 60 20 50"/>"#,
    ));
    assert!(d.curves[0].polyline.vertices().len() > 10);
}

#[test]
fn transforms_compose() {
    // translate on the group, rotate on the element: a 10 x 2 bar turned upright at (50, 50).
    let (d, _) = ok(&svg(
        r#"<g transform="translate(50,50)"><rect width="10" height="2" transform="rotate(90)"/></g>"#,
    ));
    let b = d.bbox().unwrap();
    assert!(
        near(b.min.x, 48.0, 1e-12) && near(b.max.x, 50.0, 1e-12),
        "{b:?}"
    );
    assert!(
        near(b.min.y, 40.0, 1e-12) && near(b.max.y, 50.0, 1e-12),
        "{b:?}"
    );
    // rotate about a point, matrix, scale, skewX: areas scale with the determinant.
    for (t, det) in [
        ("rotate(30 5 5)", 1.0),
        ("matrix(2 0 0 3 0 0)", 6.0),
        ("scale(0.5)", 0.25),
        ("skewX(30)", 1.0),
        ("translate(1) scale(2 1)", 2.0),
    ] {
        let (d, _) = ok(&svg(&format!(
            r#"<rect width="10" height="10" transform="{t}"/>"#
        )));
        assert!(near(area(&d, 0), 100.0 * det, 1e-9), "{t}: {}", area(&d, 0));
    }
    // A mirrored circle (scale(-1,1)) stays an exact circle.
    let (d, r) = ok(&svg(
        r#"<circle cx="10" cy="10" r="5" transform="scale(-1 1)"/>"#,
    ));
    assert!(near(area(&d, 0), 25.0 * m::PI, 1e-9) && !flattened(&r));
    let b = d.bbox().unwrap();
    assert!(near(b.min.x, -15.0, 1e-12));
}

#[test]
fn units_are_physical_and_must_agree() {
    let body = r#"<rect width="10" height="10"/>"#;
    let (d, _) = ok(&sized("10cm", "5cm", "0 0 200 100", body));
    assert!(near(area(&d, 0), 25.0, 1e-12)); // 0.5 mm per user unit
    let text = sized("4in", "4in", "0 0 4 4", r#"<rect width="1" height="1"/>"#);
    let (d, r) = read(text.as_bytes(), Units::Inches, Limits::default()).unwrap();
    assert_eq!(r.units_in_file, Units::Inches);
    assert!(near(area(&d, 0), 25.4 * 25.4, 1e-9));
    assert!(matches!(err(&text), SvgError::UnitsMismatch { .. }));
    for (w, h, vb) in [
        ("100", "100", "0 0 100 100"),
        ("100px", "100px", "0 0 100 100"),
        ("100pt", "100pt", "0 0 100 100"),
        ("100mm", "100in", "0 0 100 100"),
        ("100mm", "50mm", "0 0 100 100"),
        ("100mm", "100mm", "0 0 0 100"),
        ("100mm", "100mm", "0 0 100"),
        ("-1mm", "100mm", "0 0 100 100"),
    ] {
        assert!(
            matches!(err(&sized(w, h, vb, body)), SvgError::Units { .. }),
            "{w} {h} {vb}"
        );
    }
    let no_vb = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10mm\" height=\"10mm\">{body}</svg>"
    );
    assert!(matches!(err(&no_vb), SvgError::Units { .. }));
    let no_size =
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\">{body}</svg>");
    assert!(matches!(err(&no_size), SvgError::Units { .. }));
}

#[test]
fn ignored_content_is_reported() {
    let body = r#"
<sodipodi:namedview xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd" id="nv"/>
<title>part</title>
<defs><circle id="c" r="3"/></defs>
<text x="1" y="1">label</text>
<g style="fill:none;display:none"><rect width="5" height="5"/></g>
<rect width="10" height="10"/>
"#;
    let (d, r) = ok(&svg(body));
    assert_eq!(d.loops.len(), 1);
    let msgs: Vec<String> = r.warnings.iter().map(|w| w.to_string()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("<defs> (not drawn)")),
        "{msgs:?}"
    );
    assert!(msgs.iter().any(|m| m.contains("<text>")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("display: none")), "{msgs:?}");
    assert!(!msgs.iter().any(|m| m.contains("namespace")), "{msgs:?}");
    assert_eq!(msgs.len(), 3, "{msgs:?}");
    // Zero-size shapes are reported, not dropped silently.
    let (_, r) = ok(&svg(
        r#"<rect width="0" height="5"/><circle r="0"/><rect width="1" height="1"/>"#,
    ));
    assert_eq!(r.warnings.len(), 2, "{:?}", r.warnings);
}

#[test]
fn errors_name_the_line() {
    match err(&svg("<use href=\"#c\"/>")) {
        SvgError::Unsupported { line, what } => {
            assert_eq!((line, what.as_str()), (3, "the element <use>"))
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(err(&svg("<svg/>")), SvgError::Unsupported { .. }));
    for d in [
        "L 1 1",
        "M 0 0 X 1",
        "M 0",
        "M 0 0 A 1 1 0 2 0 1 1",
        "M 0 0 L 1 nan",
    ] {
        assert!(
            matches!(
                err(&svg(&format!(r#"<path d="{d}"/>"#))),
                SvgError::Syntax { line: 3, .. }
            ),
            "{d}"
        );
    }
    for t in ["rotate(1 2)", "spin(3)", "scale(1", "translate(1e999)"] {
        let e = err(&svg(&format!(
            r#"<rect width="1" height="1" transform="{t}"/>"#
        )));
        assert!(matches!(e, SvgError::Syntax { .. }), "{t}: {e:?}");
    }
    assert!(matches!(
        err(&svg(r#"<rect width="-1" height="1"/>"#)),
        SvgError::Syntax { .. }
    ));
    assert!(matches!(
        err(&svg(r#"<rect width="1mm" height="1"/>"#)),
        SvgError::Unsupported { .. }
    ));
    assert!(matches!(
        err(&svg(r#"<path d="M 0 0 L 1e9 0"/>"#)),
        SvgError::OutOfRange { .. }
    ));
    assert_eq!(err("<html/>"), SvgError::NotSvg);
    assert!(matches!(err("<svg"), SvgError::Xml { .. }));
    assert!(matches!(
        err("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>"),
        SvgError::Xml { .. }
    ));
    assert!(matches!(err("\u{0}\u{ff}"), SvgError::Xml { .. }));
    assert!(matches!(
        read(b"<svg>\xff</svg>", MM, Limits::default()),
        Err(SvgError::Xml { line: 1, .. })
    ));
    assert_eq!(err(&svg("<title>nothing</title>")), SvgError::Empty);
}

/// Never crash (AGENTS.md rule 3): deep nesting is an error, not a stack overflow.
#[test]
fn deep_nesting_is_an_error() {
    let body = format!(
        "{}<rect width=\"1\" height=\"1\"/>{}",
        "<g>".repeat(20_000),
        "</g>".repeat(20_000)
    );
    assert!(matches!(err(&svg(&body)), SvgError::TooDeep { .. }));
    let tiny = Limits {
        max_vertices: 10,
        ..Limits::default()
    };
    let text = svg(r#"<circle r="50" cx="50" cy="50" transform="scale(1 0.5)"/>"#);
    assert!(matches!(
        read(text.as_bytes(), MM, tiny),
        Err(SvgError::TooLarge { .. })
    ));
}

/// Never crash (AGENTS.md rule 3): truncations and byte mutations of a valid file give errors
/// or drawings.
#[test]
fn hostile_bytes_never_panic() {
    let mut seed = 0x6c07_8965_9e37_79b9u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let base = svg(
        r#"<g transform="rotate(10 5 5) skewX(5)"><path d="M0 0 C 1 2 3 4 5 5 S 9 9 10 0 Q 5 -5 0 0 T 2 2 A 3 2 15 1 0 8 8 z"/>
<rect x="1" y="1" width="8" height="4" rx="1"/><ellipse cx="5" cy="5" rx="2" ry="1"/>
<polygon points="0,0 5,0 5,5"/><line x1="0" y1="0" x2="3" y2="3"/></g>"#,
    );
    let b = base.as_bytes();
    for cut in 0..b.len() {
        let _ = read(&b[..cut], MM, Limits::default());
    }
    for _ in 0..4000 {
        let mut mb = b.to_vec();
        for _ in 0..1 + rnd() % 4 {
            let i = (rnd() % mb.len() as u64) as usize;
            mb[i] = if rnd() % 2 == 0 {
                rnd() as u8
            } else {
                b"0123456789.-+e ,MLHVCSQTAZmlhvcsqtaz<>/\"="[(rnd() % 41) as usize]
            };
        }
        let _ = read(&mb, MM, Limits::default());
    }
}

/// Checks a seed of the fuzz corpus (`fuzz/seeds/svg`, docs/workflow.md, "Fuzzing") against
/// the bytes generated here; `PATHCRAFT_BLESS=1` rewrites it.
fn fuzz_seed(name: &str, bytes: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/seeds/svg")
        .join(name);
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == bytes),
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
        path.display()
    );
}

/// The seeds hold what the corpus drawing (`10-svg-bracket`, copied next to them) does not:
/// every basic shape, every path command, and nested transforms.
#[test]
fn the_fuzz_seeds_are_current() {
    let shapes = svg(
        "<rect x=\"10\" y=\"10\" width=\"30\" height=\"20\" rx=\"3\"/>\n\
         <circle cx=\"70\" cy=\"20\" r=\"8\"/>\n\
         <ellipse cx=\"70\" cy=\"60\" rx=\"12\" ry=\"6\"/>\n\
         <polygon points=\"10,50 30,50 20,70\"/>\n\
         <polyline points=\"10,80 20,90 30,80 40,90\"/>\n\
         <line x1=\"50\" y1=\"80\" x2=\"90\" y2=\"90\"/>",
    );
    let paths = svg(
        "<path d=\"M10 10 H40 V30 L10 30 Z m5 5 h10 v5 l-10 0 z\"/>\n\
         <path d=\"M50,10 C60,0 70,20 80,10 S95,25 90,30 Q80,40 70,30 T50,30 z\"/>\n\
         <path d=\"M20 60 A10 10 0 1 0 40 60 a10,5 30 0,1 -20,0 z\"/>\n\
         <path d=\"M60 60l10-5 10 5-10 5zM1e1 9.5e1L2e1,9.5e1\"/>",
    );
    let transforms = sized(
        "4in",
        "4in",
        "0 0 100 100",
        "<g transform=\"translate(10 10) rotate(30)\">\n\
         <g transform=\"scale(2, 0.5) skewX(10)\">\n\
         <rect width=\"10\" height=\"10\" transform=\"matrix(1 0 0 1 5 5)\"/>\n\
         </g>\n\
         <circle cx=\"30\" cy=\"30\" r=\"5\" style=\"fill:none\"/>\n\
         <text x=\"1\" y=\"1\">ignored</text>\n\
         </g>",
    );
    ok(&shapes);
    ok(&paths);
    fuzz_seed("shapes.svg", shapes.as_bytes());
    fuzz_seed("paths.svg", paths.as_bytes());
    fuzz_seed("transforms-inch.svg", transforms.as_bytes());
}

/// The page (M2m.13): the document's size in mm from the viewBox's corner, whatever the shapes
/// cover; the ruler's marks, 190.7 mm of ticks on a 200 × 28 mm page.
#[test]
fn the_page_is_the_document_size() {
    let body = "<rect x=\"4.65\" y=\"2\" width=\"190.7\" height=\"26\"/>";
    let (d, _) = ok(&sized("200mm", "28mm", "0 0 200 28", body));
    let page = d.page.unwrap();
    assert_eq!(
        (page.min, page.max),
        (Vec2::new(0.0, 0.0), Vec2::new(200.0, 28.0))
    );
    let b = d.bbox().unwrap();
    assert!(near(b.max.x - b.min.x, 190.7, 1e-9));
    // A viewBox at another origin and scale: still the size in mm from its corner.
    let (d, _) = ok(&sized(
        "20cm",
        "10cm",
        "-5 -5 20 10",
        "<rect x=\"0\" y=\"0\" width=\"5\" height=\"5\"/>",
    ));
    assert_eq!(d.page.unwrap().max, Vec2::new(200.0, 100.0));
}
