//! M2n.2: engraved text in the app. An engraving's `geometry.text` (the text, its font, size,
//! spacing, alignment and place) is edited in the engrave editor, the fonts are the ones the
//! engine has built in, and the editor says what the text is verified against (D75) before
//! anything is calculated. A text job made in the app alone calculates and verifies; a font
//! that is not built in is an error at the Font.

use super::*;
use pathcraft_geom::Vec3;

const PLATE_PATH: &str = crate::abs!("/w/plate.stl");

/// The model of the engraved plate, generated here (golden rule 8): 50 × 30 mm and 4.7 mm
/// high, 0.3 mm under the top of the 5 mm stock, so a 0.2 mm engraving is judged for gouges.
fn plate_stl() -> Vec<u8> {
    let (min, max) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(50.0, 30.0, 4.7));
    let v = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let tris = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let mesh = pathcraft_mesh::Mesh::new((0..8).map(v).collect(), tris).unwrap();
    pathcraft_mesh::stl::write_binary(&mesh)
}

fn plate_files() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PLATE_PATH.to_owned(), plate_stl());
    host
}

fn problems(s: &Script<'_, '_>) -> String {
    format!("{:?}", s.shell().problem_lines())
}

/// A new job with a V-bit, the plate's model and a setup whose 50 × 30 × 5 mm stock stands on
/// the plate's bottom, all through the editors; with `verify`, the model is the setup's
/// *Verify against part*.
fn plate_job(s: &mut Script<'_, '_>, verify: bool) {
    s.click("New job");
    s.click("Add tool");
    s.choose("Cutter", "V-bit");
    for (label, text) in [
        ("Tool name", "vbit"),
        ("Cutter diameter (mm)", "6.35"),
        ("Included angle (deg)", "90"),
        ("Tip diameter (mm)", "0"),
        ("Flute length (mm)", "3"),
        ("Shank diameter (mm)", "6.35"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        s.type_into(label, text);
    }
    s.click("Centre cutting");
    s.click("Add the tool");
    assert_eq!(
        s.shell().selection(),
        &Selection::Tool("vbit".into()),
        "{}",
        problems(s)
    );
    s.click("Geometry");
    s.pick_file("Import part…", PLATE_PATH);
    assert_eq!(
        s.shell().selection(),
        &Selection::Part("plate".into()),
        "{}",
        problems(s)
    );
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(s, "top", [50, 30, 5]);
    s.choose("Part in stock Z", "Bottom face");
    if verify {
        s.click("Advanced setup fields");
        s.choose("Verify against part", "plate");
    }
    s.click(crate::editors::ADD_PROPERTIES);
    assert_eq!(s.shell().selected_setup(), Some("top"), "{}", problems(s));
}

/// The new engraving's editor, its feeds and depth typed and *Engrave text* ticked.
fn new_text_engraving(s: &mut Script<'_, '_>) {
    s.click("Toolpaths");
    s.click("Add engraving");
    for (label, text) in [
        ("Operation name", "text"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "600"),
        ("Plunge feed (mm/min)", "150"),
        ("Bottom (mm)", "-0.2"),
    ] {
        s.type_into(label, text);
    }
    s.click(fields::ENGRAVE_TEXT);
}

#[test]
fn a_text_engraving_made_in_the_app_alone_generates_and_verifies() {
    let mut h = harness_sized(shell_with(plate_files()), TALL);
    let s = &mut Script::new(&mut h);
    plate_job(s, true);
    new_text_engraving(s);
    // Text reads no part and no selection: their fields give way to the text's.
    assert!(s.h.query_by_label("Geometry part").is_none());
    assert!(s.h.query_by_label("Selection").is_none());
    assert!(
        s.h.query_by_label(crate::geometry_mode::SELECT_GEOMETRY)
            .is_none()
    );
    // What it is verified against is said before anything is calculated (D75).
    s.h.get_by_label_contains("Verified against part plate, this setup's Verify against part");
    s.type_into("Text", "Hi");
    s.choose("Font", "EMSReadability");
    s.type_into("Text height (mm)", "5");
    s.choose("Alignment", "Centred on the position");
    s.type_into("Text position (mm) x", "25");
    s.type_into("Text position (mm) y", "12");
    s.click("Add the operation");
    assert_eq!(
        s.shell().selection(),
        &Selection::Op("text".into()),
        "{}",
        problems(s)
    );
    let job = s.shell().job().unwrap().clone();
    assert_eq!(
        job["setups"][0]["operations"][0]["geometry"],
        json!({ "select": "all", "text": {
            "content": "Hi", "font": "EMSReadability", "size": 5.0,
            "align": "center", "at": [25.0, 12.0]
        } }),
    );
    assert_eq!(job["setups"][0]["verify_part"], json!("plate"));

    s.click("Calculate all");
    let report = s.shell().verify_report().expect("a verify report").clone();
    assert_eq!(
        report.pass,
        Some(true),
        "{:?} {}",
        report.findings,
        problems(s)
    );
    // Nothing blocks, and the program can be exported. The one warning is the model's own:
    // it lies 0.3 mm under the stock top, which no operation here faces off.
    let warnings: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.level != crate::findings::Level::Info)
        .map(|f| f.code.as_str())
        .collect();
    assert_eq!(warnings, ["unexpected_leftover"], "{:?}", report.findings);
    assert_eq!(s.shell().export_lock(), None);
    let programs = s.shell().program_files("top");
    assert_eq!(programs.len(), 1);
    assert!(programs[0].1.contains("Z-0.2"), "the engraving's depth");
}

const TEXT_OP: &str = "/setups/0/operations/0";

/// The plate job as a job file has it: one engraving of "HI" in `font`, and with `verify` the
/// plate's model as the setup's `verify_part`.
fn text_job(font: &str, verify: bool) -> Value {
    let mut job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "text" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{ "id": "vbit", "tool": {
            "number": 1, "name": "90° V-bit",
            "cutter": { "kind": "vbit", "d": 6.35, "angle": 90, "tip_d": 0 },
            "flute_length": 3, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
            "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "plate", "source": {
            "path": PLATE_PATH, "sha256": pathcraft_engine::sha256::hex(&plate_stl()),
            "format": "stl" } }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [50, 30, 5] } },
                       "material": "aluminium" },
            "wcs": { "register": "G54",
                     "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "verify_part": "plate",
            "operations": [{
                "id": "text", "tool": "vbit", "kind": { "engrave": {} },
                "geometry": { "text": {
                    "content": "HI", "font": font, "size": 7, "at": [10, 10] } },
                "feeds": { "rpm": 18000, "cut": 600, "plunge": 150 },
                "heights": { "bottom": -0.2 }
            }]
        }]
    });
    if !verify {
        job["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("verify_part");
    }
    job
}

/// The shell with `job` open and the editor of its operation `text`.
fn opened(host: MemHost, job: Value) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host), TALL);
    assert!(
        h.state_mut()
            .edit("job.open", json!({ "job": job }))
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.state_mut().select(Selection::Op("text".into()));
    h.run();
    h
}

/// The Font's choices are the engine's built-in fonts, all of them, in its order.
#[test]
fn the_fonts_offered_are_the_ones_the_engine_has_built_in() {
    let h = opened(plate_files(), text_job("EMSTech", true));
    let s = h.state();
    let mut ctx = s.op_context(0, &json!({ "engrave": {} }), "vbit");
    s.choice_context(
        &mut ctx,
        "op:text",
        &s.job().unwrap()["setups"][0]["operations"][0],
    );
    assert_eq!(ctx.fonts, pathcraft_engine::bundled_fonts::stems());
    assert!(ctx.fonts.len() >= 17 && ctx.font_texts.is_empty());
    let mut offered = Vec::new();
    walk(&op_fields("engrave", &ctx), false, &mut |f, _| {
        if let (Kind::Choice(o), "Font") = (&f.kind, f.label.as_str()) {
            offered = o.clone();
        }
    });
    assert_eq!(offered, ctx.fonts);
}

/// A job file's font that is not built in (and with no font directory, as in the tests) is
/// shown as it is, kept by an edit of another field, and an error at the Font when the
/// operation is calculated; nothing is written.
#[test]
fn a_font_that_is_not_built_in_is_an_error_at_the_font() {
    let mut h = opened(plate_files(), text_job("Nope", true));
    let s = &mut Script::new(&mut h);
    assert_eq!(
        s.shell().ws.forms["op:text"].values["/geometry/text/font"],
        "Nope"
    );
    let mut ctx = s.shell().op_context(0, &json!({ "engrave": {} }), "vbit");
    let op = s.shell().job().unwrap()["setups"][0]["operations"][0].clone();
    s.shell().choice_context(&mut ctx, "op:text", &op);
    assert_eq!(ctx.fonts.last().map(String::as_str), Some("Nope"));
    assert_eq!(
        ctx.font_texts,
        [("Nope".to_owned(), "Nope (not built in)".to_owned())]
    );
    // Another field applies with the font as it is.
    s.type_into("Text height (mm)", "6");
    s.click("Apply operation");
    let text = s
        .shell()
        .job()
        .unwrap()
        .pointer(&format!("{TEXT_OP}/geometry/text"))
        .cloned();
    assert_eq!(
        text,
        Some(json!({ "content": "HI", "font": "Nope", "size": 6.0, "at": [10.0, 10.0] })),
        "{}",
        problems(s)
    );

    s.click("Calculate all");
    let errors: Vec<_> = s
        .shell()
        .messages()
        .problems()
        .filter(|m| m.code == "font_missing")
        .cloned()
        .collect();
    assert_eq!(errors.len(), 1, "{}", problems(s));
    assert!(errors[0].text.contains("`Nope`") && errors[0].text.contains("EMSTech"));
    assert!(
        errors[0]
            .line()
            .contains(&format!("{TEXT_OP}/geometry/text/font")),
        "{}",
        errors[0].line()
    );
    assert!(s.shell().program_files("top").is_empty());
    assert!(s.shell().export_lock().is_some());
}

/// A setup with no part to verify its text against says so in the engrave editor, before
/// Calculate refuses it for the same reason (D75); with the model chosen as the setup's
/// *Verify against part* the editor names it.
#[test]
fn text_without_a_part_to_verify_against_says_so_in_the_editor() {
    let mut h = opened(plate_files(), text_job("EMSTech", false));
    let s = &mut Script::new(&mut h);
    s.h.get_by_label_contains(crate::editors::TEXT_NOT_VERIFIED);
    assert!(crate::editors::TEXT_NOT_VERIFIED.contains("Verify against part"));
    s.click("Calculate all");
    let lines = problems(s);
    assert!(
        lines.contains("unsupported") && lines.contains("verify_part"),
        "{lines}"
    );
    assert!(s.shell().program_files("top").is_empty());

    // A new engraving in the same setup says it as soon as its text is ticked.
    new_text_engraving(s);
    s.h.get_by_label_contains(crate::editors::TEXT_NOT_VERIFIED);

    let named = s.h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/verify_part", "value": "plate" }],
                "summary": "verify against the plate" }),
    );
    assert!(named.is_some(), "{}", problems(s));
    s.h.run();
    s.h.get_by_label_contains("Verified against part plate, this setup's Verify against part");
    assert!(
        s.h.query_by_label_contains("Cannot be verified yet")
            .is_none()
    );
}

/// An engraving of a drawing's contours switched to text: the part, the selection and *Select
/// geometry* give way to the text's fields, come back as they were when the switch goes off,
/// and are written absent with the text, as the validator asks (text reads no part).
#[test]
fn ticking_engrave_text_takes_the_part_and_the_selection_out() {
    let mut job = text_job("EMSTech", true);
    job["parts"].as_array_mut().unwrap().push(json!({
        "id": "drawing",
        "source": { "path": PART_PATH, "sha256": pathcraft_engine::sha256::hex(POCKET_DXF),
                    "format": "dxf" },
        "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 5]]
    }));
    job["setups"][0]["operations"][0]["geometry"] =
        json!({ "part": "drawing", "select": { "curves": [0] } });
    let mut host = plate_files();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = opened(host, job);
    let s = &mut Script::new(&mut h);
    let geometry = |s: &Script<'_, '_>| {
        s.shell()
            .job()
            .unwrap()
            .pointer(&format!("{TEXT_OP}/geometry"))
            .cloned()
            .unwrap()
    };
    assert!(shown(s.h, "Geometry part") && shown(s.h, "Selection"));
    assert!(shown(s.h, "Project onto"));
    assert!(!shown(s.h, "Text height (mm)"));

    s.click(fields::ENGRAVE_TEXT);
    assert!(!shown(s.h, "Geometry part") && !shown(s.h, "Selection"));
    assert!(!shown(s.h, crate::geometry_mode::SELECT_GEOMETRY));
    // Nor is text projected onto a part: it is engraved into the stock top.
    assert!(!shown(s.h, "Project onto"));
    assert!(shown(s.h, "Text height (mm)") && shown(s.h, "Font"));
    // Off again: the drawing's choice is as it was, and nothing changed.
    s.click(fields::ENGRAVE_TEXT);
    assert!(shown(s.h, "Geometry part") && shown(s.h, "Selection"));
    assert!(!s.shell().ws.forms["op:text"].changed());

    s.click(fields::ENGRAVE_TEXT);
    s.type_into("Text", "Hi");
    s.choose("Font", "EMSTech");
    s.type_into("Text height (mm)", "4");
    s.type_into("Letter spacing (mm)", "0.5");
    s.choose("Alignment", "Ends at the position");
    s.type_into("Text position (mm) x", "40");
    s.type_into("Text position (mm) y", "8");
    s.click("Apply operation");
    assert_eq!(
        geometry(s),
        json!({ "select": "all", "text": {
            "content": "Hi", "font": "EMSTech", "size": 4.0, "spacing": 0.5,
            "align": "right", "at": [40.0, 8.0] } }),
        "{}",
        problems(s)
    );
    // And back to the drawing: the text goes, the part and its contours are chosen anew.
    s.click(fields::ENGRAVE_TEXT);
    s.choose("Geometry part", "drawing");
    s.click("Apply operation");
    assert_eq!(
        geometry(s),
        json!({ "part": "drawing", "select": "all" }),
        "{}",
        problems(s)
    );
}
