//! DXF import: entities, units, chaining, errors and hostile input.

use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_import::Drawing;
use pathcraft_import::dxf::DxfError;
use pathcraft_import::dxf::DxfReport;
use pathcraft_import::dxf::Limits;
use pathcraft_import::dxf::read;
use pathcraft_mesh::stl::Units;

const MM: Units = Units::Millimetres;

/// A DXF file with `$INSUNITS` (when given) and the entity text.
fn dxf(insunits: Option<i64>, entities: &str) -> String {
    let header = match insunits {
        Some(u) => format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{u}\n0\nENDSEC\n"),
        None => "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n".to_owned(),
    };
    format!("{header}0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n")
}

fn line(a: (f64, f64), b: (f64, f64)) -> String {
    format!(
        "0\nLINE\n8\n0\n10\n{}\n20\n{}\n30\n0\n11\n{}\n21\n{}\n31\n0\n",
        a.0, a.1, b.0, b.1
    )
}

fn ok(text: &str) -> (Drawing, DxfReport) {
    ok_units(text, MM)
}

fn ok_units(text: &str, u: Units) -> (Drawing, DxfReport) {
    match read(text.as_bytes(), u, Limits::default()) {
        Ok(r) => r,
        Err(e) => panic!("unexpected error: {e}\n{text}"),
    }
}

fn err(text: &str) -> DxfError {
    match read(text.as_bytes(), MM, Limits::default()) {
        Ok(r) => panic!("expected an error, got {r:?}"),
        Err(e) => e,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn area(d: &Drawing, i: usize) -> f64 {
    d.loops[i].polyline.signed_area().unwrap().abs()
}

#[test]
fn four_lines_in_any_direction_chain_into_one_loop() {
    let e = [
        line((0.0, 0.0), (10.0, 0.0)),
        line((10.0, 10.0), (10.0, 0.0)), // reversed
        line((0.0, 10.0), (10.0, 10.0)), // reversed
        line((0.0, 10.0), (0.0, 0.0)),
    ]
    .concat();
    let (d, r) = ok(&dxf(Some(4), &e));
    assert_eq!((d.loops.len(), d.curves.len(), r.entities), (1, 0, 4));
    assert_eq!(d.loops[0].polyline.vertices().len(), 4);
    assert!(close(area(&d, 0), 100.0));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let b = d.bbox().unwrap();
    assert_eq!((b.min, b.max), (Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)));
    assert_eq!(r.to_string(), "DXF (units in file: mm): 4 curve entities");
}

#[test]
fn units_are_stated_and_must_agree() {
    let e = line((0.0, 0.0), (1.0, 0.0));
    let (d, r) = ok_units(&dxf(Some(1), &e), Units::Inches);
    assert_eq!(r.units_in_file, Units::Inches);
    assert_eq!(d.curves[0].polyline.vertices()[1].p, Vec2::new(25.4, 0.0));
    assert_eq!(err(&dxf(None, &e)), DxfError::UnitsMissing);
    assert_eq!(err(&dxf(Some(0), &e)), DxfError::UnitsMissing);
    assert!(matches!(
        err(&dxf(Some(6), &e)),
        DxfError::UnitsUnsupported { value: 6, line: 8 }
    ));
    assert!(matches!(
        err(&dxf(Some(1), &e)),
        DxfError::UnitsMismatch {
            file: Units::Inches,
            part: Units::Millimetres,
            ..
        }
    ));
}

#[test]
fn circles_arcs_and_mirrored_planes() {
    let circle = "0\nCIRCLE\n10\n5\n20\n0\n40\n2\n";
    let (d, _) = ok(&dxf(Some(4), circle));
    assert!(close(area(&d, 0), 4.0 * m::PI));
    let b = d.bbox().unwrap();
    assert_eq!((b.min, b.max), (Vec2::new(3.0, -2.0), Vec2::new(7.0, 2.0)));
    // Extrusion −Z mirrors x in the object coordinate system.
    let mirrored = "0\nCIRCLE\n10\n5\n20\n0\n40\n2\n210\n0\n220\n0\n230\n-1\n";
    let b = ok(&dxf(Some(4), mirrored)).0.bbox().unwrap();
    assert_eq!(
        (b.min, b.max),
        (Vec2::new(-7.0, -2.0), Vec2::new(-3.0, 2.0))
    );
    let tilted = "0\nCIRCLE\n10\n5\n20\n0\n40\n2\n210\n1\n220\n0\n230\n0\n";
    assert!(matches!(
        err(&dxf(Some(4), tilted)),
        DxfError::Unsupported { .. }
    ));

    // A 270° arc (split into two segments) closed by two lines: a "pac-man" of radius 3.
    let pac = [
        "0\nARC\n10\n0\n20\n0\n40\n3\n50\n0\n51\n270\n".to_owned(),
        line((0.0, -3.0), (0.0, 0.0)),
        line((0.0, 0.0), (3.0, 0.0)),
    ]
    .concat();
    let (d, _) = ok(&dxf(Some(4), &pac));
    assert_eq!(d.loops.len(), 1);
    assert!(close(area(&d, 0), 0.75 * m::PI * 9.0));
    assert!(close(d.loops[0].polyline.length(), 1.5 * m::PI * 3.0 + 6.0));
    // A mirrored arc keeps its shape, reflected: still 3/4 of the circle.
    let mpac = pac.replacen("51\n270\n", "51\n270\n230\n-1\n", 1);
    let mpac = mpac.replace(
        &line((0.0, 0.0), (3.0, 0.0)),
        &line((0.0, 0.0), (-3.0, 0.0)),
    );
    let (d, _) = ok(&dxf(Some(4), &mpac));
    assert_eq!(d.loops.len(), 1, "{d:?}");
    assert!(close(area(&d, 0), 0.75 * m::PI * 9.0));
    for bad in ["40\n0\n", "40\n-1\n"] {
        let e = format!("0\nCIRCLE\n10\n0\n20\n0\n{bad}");
        assert!(matches!(err(&dxf(Some(4), &e)), DxfError::Syntax { .. }));
    }
}

#[test]
fn polylines_old_and_new() {
    // A slot of width 2 and straight length 4 as a closed LWPOLYLINE with bulges.
    let lw = "0\nLWPOLYLINE\n90\n4\n70\n1\n10\n0\n20\n-1\n10\n4\n20\n-1\n42\n1\n10\n4\n20\n1\n10\n0\n20\n1\n42\n1\n";
    let (d, _) = ok(&dxf(Some(4), lw));
    assert!(close(area(&d, 0), 8.0 + m::PI));
    // The same as an old-style POLYLINE with VERTEX entities.
    let old = "0\nPOLYLINE\n66\n1\n70\n1\n10\n0\n20\n0\n0\nVERTEX\n10\n0\n20\n-1\n0\nVERTEX\n10\n4\n20\n-1\n42\n1\n0\nVERTEX\n10\n4\n20\n1\n0\nVERTEX\n10\n0\n20\n1\n42\n1\n0\nSEQEND\n";
    let (d, _) = ok(&dxf(Some(4), old));
    assert!(close(area(&d, 0), 8.0 + m::PI));
    // A closed polyline that repeats its first vertex loses the copy, with a warning.
    let rep = "0\nLWPOLYLINE\n70\n1\n10\n0\n20\n0\n10\n1\n20\n0\n10\n1\n20\n1\n10\n0\n20\n0\n";
    let (d, r) = ok(&dxf(Some(4), rep));
    assert_eq!(d.loops[0].polyline.vertices().len(), 3);
    assert!(r.warnings.iter().any(|w| w.message.contains("duplicate")));
    let fitted = "0\nPOLYLINE\n70\n4\n0\nSEQEND\n";
    assert!(matches!(
        err(&dxf(Some(4), fitted)),
        DxfError::Unsupported { .. }
    ));
    let unterminated = "0\nPOLYLINE\n70\n0\n0\nVERTEX\n10\n0\n20\n0\n";
    assert!(matches!(
        err(&dxf(Some(4), unterminated)),
        DxfError::Syntax { .. }
    ));
    let stray = "0\nVERTEX\n10\n0\n20\n0\n";
    assert!(matches!(err(&dxf(Some(4), stray)), DxfError::Syntax { .. }));
    let wide = "0\nLWPOLYLINE\n43\n0.5\n10\n0\n20\n0\n10\n1\n20\n0\n";
    let (_, r) = ok(&dxf(Some(4), wide));
    assert!(r.warnings.iter().any(|w| w.message.contains("width")));
}

#[test]
fn annotations_warn_and_unknown_geometry_fails() {
    let e = [
        "0\nTEXT\n10\n0\n20\n0\n1\nhello\n".to_owned(),
        "0\nTEXT\n10\n0\n20\n0\n1\nagain\n".to_owned(),
        line((0.0, 0.0), (1.0, 0.0)),
        "0\nLINE\n67\n1\n10\n0\n20\n0\n11\n5\n21\n5\n".to_owned(),
    ]
    .concat();
    let (d, r) = ok(&dxf(Some(4), &e));
    assert_eq!((d.loops.len(), d.curves.len()), (0, 1));
    let msgs: Vec<String> = r.warnings.iter().map(|w| w.to_string()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("2 TEXT entities")),
        "{msgs:?}"
    );
    assert!(msgs.iter().any(|m| m.contains("1 paper-space")), "{msgs:?}");
    for kind in ["SPLINE", "ELLIPSE", "INSERT", "3DFACE"] {
        let e = format!("{}0\n{kind}\n10\n0\n", line((0.0, 0.0), (1.0, 0.0)));
        match err(&dxf(Some(4), &e)) {
            DxfError::Unsupported { what, line } => {
                assert!(what.contains(kind));
                assert_eq!(line, 32, "{kind}"); // the line of the entity's type name
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(err(&dxf(Some(4), "0\nTEXT\n1\nx\n")), DxfError::Empty);
}

#[test]
fn chaining_joins_tiny_gaps_and_reports_branches() {
    // Gaps of 5e-5 mm are closed; the snapped loop is exactly closed.
    let e = [
        line((0.0, 0.0), (10.0, 0.0)),
        line((10.0, 0.00005), (10.0, 10.0)),
        line((10.0, 10.0), (0.0, 10.0)),
        line((0.0, 10.0), (0.00005, 0.0)),
    ]
    .concat();
    let (d, _) = ok(&dxf(Some(4), &e));
    assert_eq!(d.loops.len(), 1);
    // A 0.001 mm gap stays open.
    let e = [
        line((0.0, 0.0), (10.0, 0.0)),
        line((10.0, 0.001), (10.0, 10.0)),
    ]
    .concat();
    let (d, _) = ok(&dxf(Some(4), &e));
    assert_eq!((d.loops.len(), d.curves.len()), (0, 2));
    // Three lines from one point: a branch warning, and the result is deterministic.
    let e = [
        line((0.0, 0.0), (1.0, 0.0)),
        line((0.0, 0.0), (0.0, 1.0)),
        line((0.0, 0.0), (-1.0, 0.0)),
    ]
    .concat();
    let (d, r) = ok(&dxf(Some(4), &e));
    assert_eq!(d.curves.len(), 2);
    assert!(
        r.warnings
            .iter()
            .any(|w| w.message.contains("curve ends meet"))
    );
    assert_eq!(ok(&dxf(Some(4), &e)).0, d);
    // Outputs keep file order: the loop from line 1 comes before the one after it.
    let e = [
        "0\nCIRCLE\n10\n50\n20\n0\n40\n1\n".to_owned(),
        line((0.0, 0.0), (1.0, 0.0)),
        line((1.0, 0.0), (0.0, 1.0)),
        line((0.0, 1.0), (0.0, 0.0)),
    ]
    .concat();
    let (d, _) = ok(&dxf(Some(4), &e));
    assert!(d.loops[0].line < d.loops[1].line);
    assert!(close(area(&d, 0), m::PI) && close(area(&d, 1), 0.5));
}

#[test]
fn degenerate_geometry() {
    // A zero-length line is ignored with a warning; two lines back and forth enclose nothing.
    let (d, r) = ok(&dxf(
        Some(4),
        &[line((1.0, 1.0), (1.0, 1.0)), line((0.0, 0.0), (1.0, 0.0))].concat(),
    ));
    assert_eq!(d.curves.len(), 1);
    assert!(r.warnings.iter().any(|w| w.message.contains("zero length")));
    let e = [line((0.0, 0.0), (1.0, 0.0)), line((1.0, 0.0), (0.0, 0.0))].concat();
    // Chained, the two lines return to the start but have only 2 distinct vertices.
    let (d, _) = ok(&dxf(Some(4), &e));
    assert_eq!((d.loops.len(), d.curves.len()), (0, 1));
    let e = format!("0\nLINE\n10\n0\n20\n0\n11\n{}\n21\n0\n", 2e6);
    assert!(matches!(
        err(&dxf(Some(4), &e)),
        DxfError::OutOfRange { .. }
    ));
}

#[test]
fn syntax_errors_and_formatting() {
    assert_eq!(err("AutoCAD Binary DXF\r\n\x1a\0"), DxfError::Binary);
    assert!(matches!(err("0\nSECTION\n2\n"), DxfError::Syntax { .. }));
    assert!(matches!(
        err("abc\nSECTION\n"),
        DxfError::Syntax { line: 1, .. }
    ));
    assert!(matches!(
        err("0\nSECTION\n2\nHEADER\n"),
        DxfError::Syntax { .. }
    ));
    for bad in ["nan", "inf", "1e999", "x"] {
        let e = format!("0\nLINE\n10\n{bad}\n20\n0\n11\n1\n21\n0\n");
        assert!(
            matches!(err(&dxf(Some(4), &e)), DxfError::BadNumber { .. }),
            "{bad}"
        );
    }
    assert!(matches!(
        err(&dxf(Some(4), "0\nLINE\n10\n0\n20\n0\n11\n1\n")),
        DxfError::Syntax { .. }
    ));
    // CRLF line endings and padded group codes, as many exporters write them.
    let crlf = dxf(Some(4), &line((0.0, 0.0), (2.0, 0.0)))
        .replace("\n0\n", "\n  0\n")
        .replace('\n', "\r\n");
    let (d, _) = ok(&crlf);
    assert_eq!(d.curves[0].polyline.length(), 2.0);
    let long = "1".repeat(5000);
    assert!(matches!(err(&long), DxfError::TooLarge { .. }));
    let tiny = Limits {
        max_vertices: 3,
        ..Limits::default()
    };
    let e = [line((0.0, 0.0), (1.0, 0.0)), line((1.0, 0.0), (2.0, 0.0))].concat();
    assert!(matches!(
        read(dxf(Some(4), &e).as_bytes(), MM, tiny),
        Err(DxfError::TooLarge { .. })
    ));
}

/// Never crash (AGENTS.md rule 3): truncations and byte mutations of valid files give errors
/// or drawings.
#[test]
fn hostile_bytes_never_panic() {
    let mut seed = 0x0123_4567_89ab_cdefu64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let samples = [
        dxf(Some(4), &[
            line((0.0, 0.0), (10.0, 0.0)),
            "0\nARC\n10\n0\n20\n0\n40\n3\n50\n0\n51\n270\n".to_owned(),
            "0\nLWPOLYLINE\n70\n1\n10\n0\n20\n-1\n10\n4\n20\n-1\n42\n1\n10\n4\n20\n1\n".to_owned(),
            "0\nPOLYLINE\n70\n1\n0\nVERTEX\n10\n0\n20\n0\n0\nVERTEX\n10\n1\n20\n0\n42\n-0.5\n0\nVERTEX\n10\n1\n20\n1\n0\nSEQEND\n".to_owned(),
            "0\nCIRCLE\n10\n0\n20\n0\n40\n2\n230\n-1\n".to_owned(),
        ].concat()),
    ];
    for base in &samples {
        let b = base.as_bytes();
        for cut in 0..b.len() {
            let _ = read(&b[..cut], MM, Limits::default());
        }
        for _ in 0..4000 {
            let mut m = b.to_vec();
            for _ in 0..1 + rnd() % 4 {
                let i = (rnd() % m.len() as u64) as usize;
                m[i] = if rnd() % 2 == 0 {
                    rnd() as u8
                } else {
                    b"0123456789.-+e\n \rLINEARC"[(rnd() % 24) as usize]
                };
            }
            let _ = read(&m, MM, Limits::default());
        }
    }
}

/// The page (M2m.13): the drawing extents `$EXTMIN` and `$EXTMAX`, in mm; none without them, or
/// when they are no box (a program writes ±1e20 for an empty drawing) or no numbers.
#[test]
fn the_page_is_the_drawing_extents() {
    let with = |units: i64, lo: (&str, &str), hi: (&str, &str)| {
        format!(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n9\n$EXTMIN\n10\n{}\n20\n{}\n30\n0\n\
             9\n$EXTMAX\n10\n{}\n20\n{}\n30\n0\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n\
             0\nEOF\n",
            lo.0,
            lo.1,
            hi.0,
            hi.1,
            line((1.0, 1.0), (9.0, 1.0))
        )
    };
    let (d, _) = ok(&with(4, ("0", "-2"), ("10", "5")));
    let page = d.page.unwrap();
    assert_eq!(
        (page.min, page.max),
        (Vec2::new(0.0, -2.0), Vec2::new(10.0, 5.0))
    );
    // In inches, converted.
    let (d, _) = ok_units(&with(1, ("0", "0"), ("2", "1")), Units::Inches);
    assert_eq!(d.page.unwrap().max, Vec2::new(50.8, 25.4));
    // No page.
    assert_eq!(
        ok(&dxf(Some(4), &line((0.0, 0.0), (1.0, 0.0)))).0.page,
        None
    );
    for (lo, hi) in [
        (("1e20", "1e20"), ("-1e20", "-1e20")),
        (("0", "0"), ("0", "5")),
        (("x", "0"), ("10", "5")),
        (("0", "0"), ("1e300", "5")),
    ] {
        assert_eq!(ok(&with(4, lo, hi)).0.page, None, "{lo:?} {hi:?}");
    }
}
