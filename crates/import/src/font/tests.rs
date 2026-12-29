//! Fonts generated here, in code (no font file is committed, golden rule 8), read and laid out;
//! and each malformed input a reader refuses, as a regression.

use super::*;

/// An SVG font: `H` (two stems and a bar, 700 units tall, 600 wide), `I` (a stem), `O` (a
/// closed arc), a space advance, `units-per-em` 1000, with `cap` as `cap-height` if any.
fn svg_font(cap: Option<f64>, extra: &str) -> String {
    let cap = cap.map_or(String::new(), |c| format!(" cap-height=\"{c}\""));
    format!(
        r#"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg">
<defs>
<font id="t" horiz-adv-x="500">
<font-face font-family="t" units-per-em="1000"{cap}/>
<missing-glyph horiz-adv-x="500" d="M0 0L400 0"/>
<glyph unicode="H" horiz-adv-x="700" d="M50 0V700M650 0V700M50 350H650"/>
<glyph unicode="I" horiz-adv-x="200" d="M100 0V700"/>
<glyph unicode="O" horiz-adv-x="800" d="M400 0A350 350 0 1 1 400 700A350 350 0 1 1 400 0Z"/>
{extra}
</font>
</defs>
</svg>
"#
    )
}

/// A `.jhf` record: number, pair count, pairs (`left right` first).
fn jhf_record(n: u32, pairs: &str) -> String {
    format!("{n:>5}{:>3}{pairs}\n", pairs.len() / 2)
}

/// A Hershey font of 95 records: every one a blank of width 10, but `H` (the 41st record,
/// space, index 40) with two stems and a bar from y = -12 to 9 (cap height 21).
fn jhf_font() -> String {
    let mut s = String::new();
    for k in 0..95u32 {
        let c = char::from_u32(32 + k).unwrap();
        // ' ' is -50+.., 'R' is 0: "MW" is left -5, right 5.
        let pairs = if c == 'H' {
            // left -9 right 8; stems at x -5 and 5, y -12 (F) to 9 ([); bar at y -2 (P).
            "IZ".to_owned() + "MFM[" + " R" + "WFW[" + " R" + "MPWP"
        } else {
            "MW".to_owned()
        };
        s.push_str(&jhf_record(k + 1, &pairs));
    }
    s
}

fn at(x: f64, y: f64, size: f64, align: Align) -> Layout {
    Layout {
        size,
        spacing: 0.0,
        align,
        at: Vec2::new(x, y),
    }
}

fn ys(d: &Drawing) -> (f64, f64) {
    let b = d.bbox().unwrap();
    (b.min.y, b.max.y)
}

#[test]
fn an_svg_font_lays_out_capitals_size_mm_tall_on_the_baseline() {
    let f = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    assert_eq!(f.glyph_count(), 3);
    let (d, _) = layout(&f, "HI", &at(10.0, 20.0, 7.0, Align::Left)).unwrap();
    let (lo, hi) = ys(&d);
    assert!(
        (lo - 20.0).abs() < 1e-9 && (hi - 27.0).abs() < 1e-9,
        "{lo} {hi}"
    );
    // H's stems at 0.05·7/0.7 … and I at H's advance (700 units = 7 mm) + 100 units.
    let b = d.bbox().unwrap();
    assert!((b.min.x - 10.5).abs() < 1e-9, "{}", b.min.x);
    assert!((b.max.x - (10.0 + 7.0 + 1.0)).abs() < 1e-9, "{}", b.max.x);
    // Open strokes: H's three, I's one.
    assert_eq!(d.curves.len(), 4);
    assert!(d.loops.is_empty());
}

#[test]
fn a_stated_cap_height_sets_the_scale() {
    let f = svg_font::read(svg_font(Some(350.0), "").as_bytes()).unwrap();
    let (d, _) = layout(&f, "I", &at(0.0, 0.0, 7.0, Align::Left)).unwrap();
    assert!((ys(&d).1 - 14.0).abs() < 1e-9);
}

#[test]
fn alignment_moves_the_line_by_its_advance() {
    let f = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    let x = |align| {
        let (d, _) = layout(
            &f,
            "II",
            &Layout {
                spacing: 1.0,
                ..at(0.0, 0.0, 7.0, align)
            },
        )
        .unwrap();
        d.bbox().unwrap().min.x
    };
    // The line: 2 mm + 1 mm spacing + 2 mm = 5 mm; the first stem 1 mm in.
    assert!((x(Align::Left) - 1.0).abs() < 1e-9);
    assert!((x(Align::Center) - (1.0 - 2.5)).abs() < 1e-9);
    assert!((x(Align::Right) - (1.0 - 5.0)).abs() < 1e-9);
}

#[test]
fn a_closed_glyph_is_a_loop_and_a_space_advances() {
    let f = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    let (d, _) = layout(&f, "O O", &at(0.0, 0.0, 7.0, Align::Left)).unwrap();
    assert_eq!(d.loops.len(), 2);
    let b = d.bbox().unwrap();
    // O 8 mm + space 5 mm + O 8 mm; the second O ends 0.5 mm before its advance.
    assert!((b.max.x - 20.5).abs() < 1e-6, "{}", b.max.x);
}

#[test]
fn every_missing_character_is_named_once() {
    let f = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    let e = layout(&f, "HxIyx", &at(0.0, 0.0, 7.0, Align::Left)).unwrap_err();
    assert_eq!(
        e,
        FontError::GlyphsMissing {
            chars: vec!['x', 'y']
        }
    );
    assert_eq!(e.to_string(), "the font has no glyph for 'x', 'y'");
}

#[test]
fn bad_layouts_are_errors() {
    let f = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    for (content, l, what) in [
        ("", at(0.0, 0.0, 7.0, Align::Left), "content"),
        ("  ", at(0.0, 0.0, 7.0, Align::Left), "content"),
        ("H\nI", at(0.0, 0.0, 7.0, Align::Left), "content"),
        ("H", at(0.0, 0.0, 0.0, Align::Left), "size"),
        ("H", at(0.0, 0.0, -1.0, Align::Left), "size"),
        ("H", at(0.0, 0.0, f64::NAN, Align::Left), "size"),
        ("H", at(0.0, 0.0, 1e9, Align::Left), "size"),
        ("H", at(f64::INFINITY, 0.0, 7.0, Align::Left), "at"),
        ("H", at(0.0, f64::NAN, 7.0, Align::Left), "at"),
        (
            "H",
            Layout {
                spacing: f64::NAN,
                ..at(0.0, 0.0, 7.0, Align::Left)
            },
            "spacing",
        ),
    ] {
        match layout(&f, content, &l) {
            Err(FontError::BadValue { what: w, .. }) => assert_eq!(w, what, "{content:?}"),
            other => panic!("{content:?} {l:?}: {other:?}"),
        }
    }
    let long = "I".repeat(MAX_TEXT_CHARS + 1);
    assert!(matches!(
        layout(&f, &long, &at(0.0, 0.0, 7.0, Align::Left)),
        Err(FontError::TooLarge { .. })
    ));
    // The text reaching beyond the coordinate bound.
    let e = layout(&f, &"I".repeat(4000), &at(9.9e5, 0.0, 1000.0, Align::Left)).unwrap_err();
    assert!(matches!(e, FontError::BadValue { what: "at", .. }), "{e:?}");
}

#[test]
fn malformed_svg_fonts_are_errors() {
    let no_font = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0L1 1"/></svg>"#;
    assert!(matches!(
        svg_font::read(no_font.as_bytes()),
        Err(FontError::NoFont { .. })
    ));
    let two = svg_font(None, "").replace(
        "</defs>",
        "<font horiz-adv-x=\"1\"><glyph unicode=\"a\" d=\"M0 0L1 1\"/></font></defs>",
    );
    assert!(matches!(
        svg_font::read(two.as_bytes()),
        Err(FontError::NoFont { .. })
    ));
    for (extra, expect_line) in [
        (r#"<glyph unicode="a" d="M0 0L"/>"#, true),
        (r#"<glyph unicode="a" d="L0 0"/>"#, true),
        (
            r#"<glyph unicode="a" horiz-adv-x="NaN" d="M0 0L1 1"/>"#,
            true,
        ),
        (
            r#"<glyph unicode="a" horiz-adv-x="1e300" d="M0 0L1 1"/>"#,
            true,
        ),
        (
            r#"<glyph unicode="a" horiz-adv-x="-5" d="M0 0L1 1"/>"#,
            true,
        ),
    ] {
        let e = svg_font::read(svg_font(None, extra).as_bytes()).unwrap_err();
        assert!(
            matches!(e, FontError::Syntax { .. }) == expect_line,
            "{extra}: {e:?}"
        );
    }
    let bad_em = svg_font(None, "").replace("units-per-em=\"1000\"", "units-per-em=\"0\"");
    assert!(matches!(
        svg_font::read(bad_em.as_bytes()),
        Err(FontError::Syntax { .. })
    ));
    let no_h = svg_font(None, "").replace("unicode=\"H\"", "unicode=\"h\"");
    assert_eq!(
        svg_font::read(no_h.as_bytes()).unwrap_err(),
        FontError::NoCapHeight
    );
    assert!(svg_font::read(b"\xff\xfe").is_err());
    assert!(svg_font::read(b"<svg").is_err());
    let deep = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\">{}{}</svg>",
        "<g>".repeat(200),
        "</g>".repeat(200)
    );
    assert!(svg_font::read(deep.as_bytes()).is_err());
    let dtd = "<!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    assert!(svg_font::read(dtd.as_bytes()).is_err());
    // An internal subset after an external identifier is refused too; one without, as the
    // bundled Hershey fonts start (D153), is read: it declares no entities.
    let dtd = "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\" [<!ENTITY a \"b\">]>\
               <svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    assert!(svg_font::read(dtd.as_bytes()).is_err());
    let font = "<?xml version=\"1.0\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
                \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" >\n\
                <svg xmlns=\"http://www.w3.org/2000/svg\"><defs><font horiz-adv-x=\"500\">\
                <font-face units-per-em=\"1000\" cap-height=\"700\"/>\
                <glyph unicode=\"I\" d=\"M 0 0 L 0 700\"/></font></defs></svg>";
    let f = svg_font::read(font.as_bytes()).unwrap();
    assert!(f.has('I'));
    // The external DTD is never read: with its system identifier naming a file that is there
    // and declares an entity, a use of that entity is still undefined.
    let dir = std::env::temp_dir().join(format!("pathcraft-dtd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dtd_file = dir.join("ent.dtd");
    std::fs::write(&dtd_file, "<!ENTITY x \"I\">").unwrap();
    for system in [
        dtd_file.display().to_string(),
        format!("file://{}", dtd_file.display()),
    ] {
        let uses = format!(
            "<!DOCTYPE svg SYSTEM \"{system}\"><svg xmlns=\"http://www.w3.org/2000/svg\"><defs>\
             <font horiz-adv-x=\"500\"><font-face cap-height=\"700\"/>\
             <glyph unicode=\"&x;\" d=\"M 0 0 L 0 700\"/></font></defs></svg>"
        );
        assert!(svg_font::external_doctype_only(&uses));
        let err = svg_font::read(uses.as_bytes()).unwrap_err();
        assert!(
            err.to_string().contains("unknown entity reference 'x'"),
            "{system}: {err}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
    // A decoy declaration in a comment before one with an entity subset is refused, and so
    // is any `<!ENTITY`, even in a comment (review of #234: flat repetition of one large
    // entity would expand a small file a thousandfold).
    let decoy = "<!-- <!DOCTYPE x> --><!DOCTYPE svg [<!ENTITY a \"I\">]>\
                 <svg xmlns=\"http://www.w3.org/2000/svg\"><defs><font horiz-adv-x=\"500\">\
                 <font-face cap-height=\"700\"/><glyph unicode=\"&a;\" d=\"M 0 0 L 0 700\"/>\
                 </font></defs></svg>";
    assert!(!svg_font::external_doctype_only(decoy));
    assert!(svg_font::read(decoy.as_bytes()).is_err());
    let entity = "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\"><!-- <!ENTITY a \"b\"> -->\
                  <svg xmlns=\"http://www.w3.org/2000/svg\"><defs><font horiz-adv-x=\"500\">\
                  <font-face cap-height=\"700\"/><glyph unicode=\"I\" d=\"M 0 0 L 0 700\"/>\
                  </font></defs></svg>";
    assert!(!svg_font::external_doctype_only(entity));
    assert!(svg_font::read(entity.as_bytes()).is_err());
    let two = "<!DOCTYPE svg SYSTEM \"a.dtd\"><!-- <!DOCTYPE svg SYSTEM \"b.dtd\"> --><svg/>";
    assert!(!svg_font::external_doctype_only(two));
    // A `[` inside the quoted identifiers is no subset.
    assert!(svg_font::external_doctype_only(
        "<!DOCTYPE svg PUBLIC \"a[b\" 'c[d'><svg/>"
    ));
    assert!(!svg_font::external_doctype_only("<!DOCTYPE svg"));
    let huge = vec![b' '; MAX_FONT_BYTES + 1];
    assert!(matches!(
        svg_font::read(&huge),
        Err(FontError::TooLarge { .. })
    ));
}

#[test]
fn ligatures_and_second_glyphs_are_counted_not_used() {
    let f = svg_font::read(
        svg_font(None, r#"<glyph unicode="fi" d="M0 0L1 1"/><glyph unicode="I" horiz-adv-x="900" d="M0 0V100"/>"#)
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(f.glyph_count(), 3);
    assert_eq!(f.warnings.len(), 2, "{:?}", f.warnings);
    // The first I (200 units) is the one used.
    let (d, _) = layout(&f, "I", &at(0.0, 0.0, 7.0, Align::Left)).unwrap();
    assert!((d.bbox().unwrap().min.x - 1.0).abs() < 1e-9);
}

#[test]
fn a_hershey_font_maps_records_to_ascii_and_measures_h() {
    let f = hershey::read(jhf_font().as_bytes()).unwrap();
    assert_eq!(f.glyph_count(), 95);
    assert!(f.has(' ') && f.has('~') && f.has('H'));
    let (d, _) = layout(&f, "H H", &at(0.0, 0.0, 21.0, Align::Left)).unwrap();
    let (lo, hi) = ys(&d);
    assert!(lo.abs() < 1e-9 && (hi - 21.0).abs() < 1e-9, "{lo} {hi}");
    // H: 17 wide (I to Z: -9 to 8), its stems 4 and 14 in; the space 10 wide: the second H's
    // right stem at 17 + 10 + 14.
    let b = d.bbox().unwrap();
    assert!(
        (b.min.x - 4.0).abs() < 1e-9 && (b.max.x - 41.0).abs() < 1e-9,
        "{b:?}"
    );
    assert_eq!(d.curves.len(), 6);
}

#[test]
fn hershey_records_continue_over_line_breaks_and_extra_records_are_reported() {
    let mut s = jhf_font();
    // H's record (the 41st line) broken after 12 characters, as long records are.
    let lines: Vec<String> = s.lines().map(str::to_owned).collect();
    let h = &lines[40];
    let (a, b) = h.split_at(12);
    let mut out: Vec<String> = lines[..40].to_vec();
    out.push(a.to_owned());
    out.push(b.to_owned());
    out.extend(lines[41..].iter().cloned());
    out.push(jhf_record(96, "MW").trim_end().to_owned());
    s = out.join("\r\n");
    let f = hershey::read(s.as_bytes()).unwrap();
    assert_eq!(f.glyph_count(), 95);
    assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
    let (d, _) = layout(&f, "H", &at(0.0, 0.0, 21.0, Align::Left)).unwrap();
    assert_eq!(d.curves.len(), 3);
}

#[test]
fn malformed_hershey_fonts_are_errors() {
    let font = jhf_font();
    let cases: Vec<(String, &str)> = vec![
        (String::new(), "empty"),
        ("\n\n".to_owned(), "blank lines"),
        ("    1  2MW".to_owned(), "ends inside a record"),
        ("    1  0".to_owned(), "no extent pair"),
        ("    x  1MW\n".to_owned(), "a letter in the number"),
        ("       1MW\n".to_owned(), "no digits"),
        (
            "    1999MW\n".to_owned(),
            "more pairs than the record holds",
        ),
        ("    1  1WM\n".to_owned(), "right before left"),
        ("    1  2MW\u{7f}R\n".to_owned(), "not printable"),
        (
            font.replacen("MFM[", "MFMF", 1)
                .replacen("WFW[", "WFWF", 1)
                .replacen("MPWP", "MFWF", 1),
            "a flat H",
        ),
        (font.lines().take(40).collect::<Vec<_>>().join("\n"), "no H"),
    ];
    for (text, what) in cases {
        assert!(hershey::read(text.as_bytes()).is_err(), "{what}");
    }
    let huge = vec![b'M'; MAX_FONT_BYTES + 1];
    assert!(matches!(
        hershey::read(&huge),
        Err(FontError::TooLarge { .. })
    ));
    let many: String = (0..=MAX_GLYPHS as u32)
        .map(|k| jhf_record(k, "MW"))
        .collect();
    assert!(matches!(
        hershey::read(many.as_bytes()),
        Err(FontError::TooLarge { .. })
    ));
}

/// `size` is the cap height, in both formats and at every size: the top of `H` stands `size`
/// mm above the baseline through `at` (not the em height, not the ascent).
#[test]
fn the_cap_height_is_the_size() {
    let svg = svg_font::read(svg_font(None, "").as_bytes()).unwrap();
    let stated = svg_font::read(svg_font(Some(700.0), "").as_bytes()).unwrap();
    let jhf = hershey::read(jhf_font().as_bytes()).unwrap();
    for f in [&svg, &stated, &jhf] {
        for size in [0.5, 3.0, 7.0, 25.4, 100.0] {
            let (d, _) = layout(f, "H", &at(3.0, -2.0, size, Align::Left)).unwrap();
            let (lo, hi) = ys(&d);
            assert!((lo + 2.0).abs() < 1e-9, "{size}: baseline {lo}");
            assert!(
                (hi - lo - size).abs() < 1e-9 * size.max(1.0),
                "{size}: cap {}",
                hi - lo
            );
        }
    }
}

/// Review of #509, B1: a glyph is never dropped from the text unsaid. A glyph drawn by child
/// elements is refused when the font is read; a glyph of moves only (SVG) or of lone points
/// (Hershey) for a character that is not white space is refused when the text uses it.
#[test]
fn a_glyph_that_draws_nothing_is_never_dropped_unsaid() {
    let children = svg_font(
        None,
        r#"<glyph unicode="A" horiz-adv-x="500"><path d="M0 0L250 700L500 0"/></glyph>"#,
    );
    match svg_font::read(children.as_bytes()) {
        Err(FontError::Syntax { message, .. }) => assert!(message.contains("<path>"), "{message}"),
        other => panic!("{other:?}"),
    }
    let f = svg_font::read(
        svg_font(
            None,
            r#"<glyph unicode="." horiz-adv-x="200" d="M100 0"/><glyph unicode=" " horiz-adv-x="300"/>"#,
        )
        .as_bytes(),
    )
    .unwrap();
    let e = layout(&f, "H.H.", &at(0.0, 0.0, 7.0, Align::Left)).unwrap_err();
    assert_eq!(e, FontError::GlyphsEmpty { chars: vec!['.'] });
    assert!(e.to_string().contains("'.'"), "{e}");
    // A space glyph that draws nothing is a space.
    assert!(layout(&f, "H H", &at(0.0, 0.0, 7.0, Align::Left)).is_ok());

    // Hershey: '.' (the 15th record) a lone point.
    let lines: Vec<String> = jhf_font().lines().map(str::to_owned).collect();
    let mut out = lines.clone();
    out[14] = jhf_record(15, "MWRR").trim_end().to_owned();
    let f = hershey::read(out.join("\n").as_bytes()).unwrap();
    assert_eq!(
        layout(&f, "H.H", &at(0.0, 0.0, 21.0, Align::Left)).unwrap_err(),
        FontError::GlyphsEmpty { chars: vec!['.'] }
    );
    assert!(layout(&f, "H H", &at(0.0, 0.0, 21.0, Align::Left)).is_ok());
}

/// Review of #509, S1 and nits: what the layout does not apply is a warning: kerning pairs, a
/// glyph origin, a second `font-face`. A glyph with an empty `unicode` is no ligature, and a
/// negative font-level advance is an error when the font is read.
#[test]
fn kerning_origins_and_extra_faces_are_warnings() {
    let f = svg_font::read(
        svg_font(
            None,
            r#"<hkern u1="H" u2="I" k="400"/><vkern u1="H" u2="I" k="1"/><glyph unicode="" d="M0 0L1 1"/>"#,
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
    assert!(
        f.warnings[0].message.starts_with("2 kerning pairs"),
        "{:?}",
        f.warnings
    );
    let origin = svg_font(None, "").replace(
        "<font id=\"t\" horiz-adv-x=\"500\">",
        "<font id=\"t\" horiz-adv-x=\"500\" horiz-origin-x=\"20\">",
    );
    let f = svg_font::read(origin.as_bytes()).unwrap();
    assert!(
        f.warnings
            .iter()
            .any(|w| w.message.starts_with("horiz-origin-x")),
        "{:?}",
        f.warnings
    );
    let faces = svg_font(None, "<font-face font-family=\"u\" units-per-em=\"2000\"/>");
    let f = svg_font::read(faces.as_bytes()).unwrap();
    assert!(
        f.warnings.iter().any(|w| w.message.contains("font-face")),
        "{:?}",
        f.warnings
    );
    let negative = svg_font(None, "").replace("horiz-adv-x=\"500\">", "horiz-adv-x=\"-5\">");
    match svg_font::read(negative.as_bytes()) {
        Err(FontError::Syntax { message, .. }) => assert!(message.contains("below 0")),
        other => panic!("{other:?}"),
    }
}

/// Review of #509, S4: a glyph that reaches beyond the coordinate bound because of the font
/// (a tiny cap height) is the font's error, not the position's.
#[test]
fn a_tiny_cap_height_is_the_fonts_fault() {
    let f = svg_font::read(svg_font(Some(1e-300), "").as_bytes()).unwrap();
    match layout(&f, "H", &at(0.0, 0.0, 7.0, Align::Left)) {
        Err(FontError::Path { message, .. }) => {
            assert!(message.contains("cap height"), "{message}")
        }
        other => panic!("{other:?}"),
    }
}
