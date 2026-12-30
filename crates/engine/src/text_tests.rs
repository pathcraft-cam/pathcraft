//! Engraved text through `job.run` (D78, M5.4): a line laid out with a font from the fonts
//! directory, read through the host, engraved like a drawing's curves; and each way the font
//! can be missing or wrong is an error at the text's `font`, with nothing written.

use super::*;
use crate::tests::MemHost;
use pathcraft_geom::Vec3;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// An SVG font generated here (no font file is committed, golden rule 8): `H` and `I`, 700 units
/// tall, `H` 700 units wide, `I` 200, a space 300.
fn font() -> String {
    r#"<svg xmlns="http://www.w3.org/2000/svg"><defs><font horiz-adv-x="300">
<font-face units-per-em="1000"/>
<glyph unicode="H" horiz-adv-x="700" d="M100 0V700M600 0V700M100 350H600"/>
<glyph unicode="I" horiz-adv-x="200" d="M100 0V700"/>
</font></defs></svg>"#
        .to_owned()
}

/// A closed box of 12 outward triangles.
fn box_mesh(min: Vec3, max: Vec3) -> pathcraft_mesh::Mesh {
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
    pathcraft_mesh::Mesh::new((0..8).map(v).collect(), tris).unwrap()
}

/// A 50 × 30 × 5 stock, one V-bit engraving of `text` 0.2 mm deep, the font `files` under
/// `fonts/`. The verify part is the plate 0.3 mm below the stock top, so the engraving is
/// judged for gouges and its place is checked here, from the program.
fn host(text: serde_json::Value, files: &[(&str, String)]) -> MemHost {
    let host = MemHost::default();
    let plate = pathcraft_mesh::stl::write_binary(&box_mesh(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(50.0, 30.0, 4.7),
    ));
    host.0
        .borrow_mut()
        .insert("t/plate.stl".to_owned(), plate.clone());
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "text" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{ "id": "vbit", "tool": {
            "number": 1, "name": "90° V-bit", "cutter": { "kind": "vbit", "d": 6.35, "angle": 90, "tip_d": 0 },
            "flute_length": 3, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
            "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "plate", "source": {
            "path": "plate.stl", "sha256": crate::sha256::hex(&plate), "format": "stl" } }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [50, 30, 5] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "verify_part": "plate",
            "operations": [{
                "id": "text", "tool": "vbit", "kind": { "engrave": {} },
                "geometry": { "text": text },
                "feeds": { "rpm": 18000, "cut": 600, "plunge": 150 },
                "heights": { "bottom": -0.2 }
            }]
        }]
    });
    host.0.borrow_mut().insert(
        "t/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    for (name, body) in files {
        host.0
            .borrow_mut()
            .insert(format!("fonts/{name}"), body.clone().into_bytes());
    }
    host
}

fn run(host: &MemHost, fonts: Option<&str>) -> Result<Value, CommandError> {
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    ctx.fonts_dir = fonts.map(str::to_owned);
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "t/job.json", "output": "out.nc" }),
    )
}

fn text() -> serde_json::Value {
    json!({ "content": "HI H", "font": "test", "size": 7, "spacing": 1, "align": "center", "at": [25, 10] })
}

/// The X and Y of every feed move at the engraving depth in the program.
fn cut_points(program: &str) -> Vec<(f64, f64)> {
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    let mut out = Vec::new();
    for l in program.lines() {
        for w in l.split(' ') {
            let v = |s: &str| s.parse::<f64>().ok();
            match w.split_at_checked(1) {
                Some(("X", n)) => x = v(n).unwrap_or(x),
                Some(("Y", n)) => y = v(n).unwrap_or(y),
                Some(("Z", n)) => z = v(n).unwrap_or(z),
                _ => {}
            }
        }
        if l.starts_with("G1") && (z + 0.2).abs() < 1e-9 {
            out.push((x, y));
        }
    }
    out
}

#[test]
fn a_line_of_text_is_engraved_where_the_layout_puts_it() {
    let host = host(text(), &[("test.svg", font())]);
    let v = run(&host, Some("fonts")).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    let program = String::from_utf8(host.0.borrow()["out.nc"].clone()).unwrap();
    let pts = cut_points(&program);
    // Scale 7 / 700 = 0.01 mm a unit. The line: H 7 + 1 + I 2 + 1 + space 3 + 1 + H 7 = 22 mm,
    // centred on x = 25, so it starts at x = 14; letters stand from y = 10 to 17.
    let (xs, ys): (Vec<f64>, Vec<f64>) = pts.iter().copied().unzip();
    let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((min(&xs) - 15.0).abs() < 1e-6, "{}", min(&xs));
    // The last H's right stem: 14 + 7 + 1 + 2 + 1 + 3 + 1 + 6 = 35.
    assert!((max(&xs) - 35.0).abs() < 1e-6, "{}", max(&xs));
    assert!((min(&ys) - 10.0).abs() < 1e-6 && (max(&ys) - 17.0).abs() < 1e-6);
    // The I's stem at 14 + 7 + 1 + 1 = 23.
    assert!(pts.iter().any(|p| (p.0 - 23.0).abs() < 1e-6), "{pts:?}");
}

#[test]
fn a_hershey_font_is_read_by_its_extension() {
    // Records of printable ASCII from the space: blanks of width 10 but H (index 40).
    let mut jhf = String::new();
    for k in 0..95u32 {
        let pairs = if k == 40 { "IZMFM[ RWFW[ RMPWP" } else { "MW" };
        jhf.push_str(&format!("{:>5}{:>3}{pairs}\n", k + 1, pairs.len() / 2));
    }
    let host = host(
        json!({ "content": "H", "font": "simplex", "size": 7, "at": [20, 10] }),
        &[("simplex.jhf", jhf)],
    );
    let v = run(&host, Some("fonts/")).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
    let program = String::from_utf8(host.0.borrow()["out.nc"].clone()).unwrap();
    let ys: Vec<f64> = cut_points(&program).iter().map(|p| p.1).collect();
    let top = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((top - 17.0).abs() < 1e-6, "{top}");
}

fn refused(host: &MemHost, fonts: Option<&str>, code: &str, words: &[&str]) {
    refused_at(
        host,
        fonts,
        code,
        words,
        "/setups/0/operations/0/geometry/text/font",
    );
}

/// `job.run` fails with `code`, its message holding `words`, at `pointer`, and writes nothing.
fn refused_at(host: &MemHost, fonts: Option<&str>, code: &str, words: &[&str], pointer: &str) {
    let before = host.0.borrow().len();
    let e = run(host, fonts).unwrap_err();
    assert_eq!(e.code, code, "{e:?}");
    for w in words {
        assert!(e.message.contains(w), "{w:?} not in {}", e.message);
    }
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. }) if p == pointer),
        "{:?}",
        e.location
    );
    assert_eq!(host.0.borrow().len(), before, "nothing written");
}

#[test]
fn a_missing_or_wrong_font_is_an_error_at_the_text() {
    let h = host(text(), &[("test.svg", font())]);
    refused(
        &h,
        None,
        code::FONT_MISSING,
        &["PATHCRAFT_FONTS_DIR", "test"],
    );
    refused(&h, Some(""), code::FONT_MISSING, &["PATHCRAFT_FONTS_DIR"]);
    refused(
        &h,
        Some("elsewhere"),
        code::FONT_MISSING,
        &["test.svg", "test.jhf"],
    );
    let both = host(
        text(),
        &[
            ("test.svg", font()),
            ("test.jhf", "    1  1MW\n".to_owned()),
        ],
    );
    refused(
        &both,
        Some("fonts"),
        code::FONT_INVALID,
        &["test.svg", "test.jhf"],
    );
    let broken = host(text(), &[("test.svg", "<svg".to_owned())]);
    refused(&broken, Some("fonts"), code::FONT_INVALID, &["test.svg"]);
    let unknown = host(
        json!({ "content": "HAL", "font": "test", "size": 7, "at": [5, 5] }),
        &[("test.svg", font())],
    );
    refused_at(
        &unknown,
        Some("fonts"),
        code::GLYPH_MISSING,
        &["'A'", "'L'"],
        "/setups/0/operations/0/geometry/text/content",
    );
}

/// Review of #509, B1 and S4: a character whose glyph draws no stroke is `glyph_missing` at the
/// text's `content`, not an engraving with the letter left out.
#[test]
fn a_glyph_that_draws_nothing_is_an_error_at_the_content() {
    let dot = font().replace(
        "</font>",
        r#"<glyph unicode="." horiz-adv-x="200" d="M100 0"/></font>"#,
    );
    let h = host(
        json!({ "content": "H.H", "font": "test", "size": 7, "at": [5, 5] }),
        &[("test.svg", dot)],
    );
    refused_at(
        &h,
        Some("fonts"),
        code::GLYPH_MISSING,
        &["'.'", "no stroke"],
        "/setups/0/operations/0/geometry/text/content",
    );
}

/// A host that reads `inner`'s files but fails to read `denied`, a file it does not call absent.
#[derive(Clone)]
struct Denied {
    inner: MemHost,
    denied: &'static str,
}

impl Host for Denied {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        if path == self.denied {
            return Err("permission denied".to_owned());
        }
        self.inner.read(path)
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.inner.write(path, bytes)
    }
    fn absent(&self, path: &str) -> bool {
        path != self.denied && self.inner.absent(path)
    }
}

/// Review of #509, S2: a font file that is there but cannot be read is `font_invalid` with the
/// host's reason, never reported as missing and never passed over for the other format.
#[test]
fn an_unreadable_font_file_is_named_with_its_reason() {
    let h = host(
        text(),
        &[
            ("test.svg", font()),
            ("test.jhf", "    1  1MW\n".to_owned()),
        ],
    );
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(
        Box::new(Denied {
            inner: h.clone(),
            denied: "fonts/test.svg",
        }),
        BTreeMap::from([(m.id.clone(), m)]),
    );
    ctx.fonts_dir = Some("fonts".to_owned());
    let e = Registry::new()
        .invoke(
            &mut ctx,
            "job.run",
            json!({ "path": "t/job.json", "output": "out.nc" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::FONT_INVALID, "{e:?}");
    assert!(
        e.message.contains("fonts/test.svg") && e.message.contains("permission denied"),
        "{}",
        e.message
    );
    assert!(!h.0.borrow().contains_key("out.nc"));
}

/// Review of #509, S3: text that runs off the stock is a `text_off_stock` warning at the text's
/// `at`, on every run, also when the plan is kept.
#[test]
fn text_off_the_stock_is_a_warning_at_its_position() {
    let h = host(
        json!({ "content": "HI H", "font": "test", "size": 7, "spacing": 1, "align": "center", "at": [45, 10] }),
        &[("test.svg", font())],
    );
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(h.clone()), BTreeMap::from([(m.id.clone(), m)]));
    ctx.fonts_dir = Some("fonts".to_owned());
    let params = json!({ "path": "t/job.json", "output": "out.nc" });
    for pass in 0..2 {
        let v = Registry::new()
            .invoke(&mut ctx, "job.run", params.clone())
            .unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
        let off: Vec<&Value> = v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == json!(code::TEXT_OFF_STOCK))
            .collect();
        assert_eq!(off.len(), 1, "run {pass}: {:#}", v["diagnostics"]);
        assert_eq!(off[0]["severity"], json!("warning"));
        assert!(
            off[0]
                .to_string()
                .contains("/setups/0/operations/0/geometry/text/at"),
            "{}",
            off[0]
        );
        // The line ends at x = 45 + 11 - 1 = 55 mm, the stock at 50.
        assert!(
            off[0]["message"].as_str().unwrap().contains("55"),
            "{}",
            off[0]
        );
        ctx.session.runs = Default::default();
    }
    // On the stock: no such warning.
    let h = host(text(), &[("test.svg", font())]);
    let v = run(&h, Some("fonts")).unwrap();
    assert!(
        !v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == json!(code::TEXT_OFF_STOCK)),
        "{:#}",
        v["diagnostics"]
    );
}

/// Review of #509, S4: a setup that only engraves text and names no `verify_part` is told so,
/// at the text, not that its operations work on several parts.
#[test]
fn text_without_a_verify_part_says_what_is_missing() {
    let h = host(text(), &[("test.svg", font())]);
    let mut job: Value = serde_json::from_slice(&h.0.borrow()["t/job.json"]).unwrap();
    job["setups"][0]
        .as_object_mut()
        .unwrap()
        .remove("verify_part");
    h.0.borrow_mut().insert(
        "t/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    refused_at(
        &h,
        Some("fonts"),
        code::UNSUPPORTED,
        &["engraves text", "verify_part"],
        "/setups/0/operations/0/geometry/text",
    );
}

/// The operations planned (not taken from the cache) on this thread since the last call.
fn planned() -> usize {
    crate::pipeline::tests_hook::take().len()
}

#[test]
fn the_plan_is_kept_until_the_text_or_its_font_changes() {
    let h = host(text(), &[("test.svg", font())]);
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(h.clone()), BTreeMap::from([(m.id.clone(), m)]));
    ctx.fonts_dir = Some("fonts".to_owned());
    let params = json!({ "path": "t/job.json", "output": "out.nc" });
    let again = |ctx: &mut Ctx| {
        Registry::new()
            .invoke(ctx, "job.run", params.clone())
            .unwrap();
        planned()
    };
    planned();
    assert_eq!(again(&mut ctx), 1);
    let first = h.0.borrow()["out.nc"].clone();
    // The judged run is reused on identical inputs; a new session plans or takes the kept plan.
    ctx.session.runs = Default::default();
    assert_eq!(again(&mut ctx), 0, "the same text and font: the kept plan");
    // The font file changes (I wider): planned again, to a program of its own.
    h.0.borrow_mut().insert(
        "fonts/test.svg".to_owned(),
        font()
            .replace("horiz-adv-x=\"200\"", "horiz-adv-x=\"400\"")
            .into_bytes(),
    );
    ctx.session.runs = Default::default();
    assert_eq!(again(&mut ctx), 1, "the font changed");
    assert_ne!(h.0.borrow()["out.nc"], first);
}

/// Engraved text reads no part (the lead's review of #509): in a job whose only part is the
/// plate, the text operation's part is none wherever one is looked up (`Job::operation_part`,
/// the strategy's context, the parts a setup machines), and every cut lies on the text, none on
/// the plate's outline.
#[test]
fn text_in_a_one_part_job_never_reads_or_engraves_that_part() {
    let h = host(text(), &[("test.svg", font())]);
    let m = Machine::from_json(MACHINE).unwrap();
    let job_text = String::from_utf8(h.0.borrow()["t/job.json"].clone()).unwrap();
    let job =
        pathcraft_job::Job::from_json(&job_text, &BTreeMap::from([(m.id.clone(), m)])).unwrap();
    assert_eq!(job.parts.len(), 1);
    let s = &job.setups[0];
    let op = &s.operations[0];
    assert_eq!(job.operation_part(op), None);
    assert!(crate::nesting::machined(&job, s).is_empty());
    let bbox = |_: &str| -> Option<pathcraft_geom::Aabb3> {
        Some(pathcraft_geom::Aabb3 {
            min: Vec3::new(0.0, 0.0, 0.0),
            max: Vec3::new(50.0, 30.0, 4.7),
        })
    };
    let c = pathcraft_strategy::Context::from_job(&job, 0, 0, &bbox).unwrap();
    assert_eq!(c.part_top, None);
    let v = run(&h, Some("fonts")).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let program = String::from_utf8(h.0.borrow()["out.nc"].clone()).unwrap();
    let pts = cut_points(&program);
    assert!(!pts.is_empty());
    for (x, y) in pts {
        assert!(
            (15.0 - 1e-6..=35.0 + 1e-6).contains(&x) && (10.0 - 1e-6..=17.0 + 1e-6).contains(&y),
            "a cut at ({x}, {y}) off the text"
        );
    }
}

/// The built-in Hershey fonts (D153) need no font directory, and a font of the same stem in
/// the directory is used in place of the built-in one.
#[test]
fn a_built_in_font_needs_no_directory_and_the_directory_overrides_it() {
    let hershey = json!({ "content": "HI H", "font": "HersheySans1", "size": 7, "spacing": 1, "align": "center", "at": [25, 10] });
    let read = |h: &MemHost| String::from_utf8(h.0.borrow()["out.nc"].clone()).unwrap();
    // No directory, and a directory without the stem: the built-in font.
    let h = host(hershey.clone(), &[]);
    run(&h, None).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let built_in = cut_points(&read(&h));
    assert!(!built_in.is_empty());
    let h = host(hershey.clone(), &[("test.svg", font())]);
    run(&h, Some("fonts")).unwrap();
    assert_eq!(cut_points(&read(&h)), built_in);
    // The directory's HersheySans1.svg (here the test font) wins: the text is laid out as the
    // test font lays it out.
    let h = host(hershey, &[("HersheySans1.svg", font())]);
    run(&h, Some("fonts")).unwrap();
    let overridden = cut_points(&read(&h));
    let t = host(text(), &[("test.svg", font())]);
    run(&t, Some("fonts")).unwrap();
    assert_eq!(overridden, cut_points(&read(&t)));
    assert_ne!(overridden, built_in);
}

/// M2n.2: what a front end says a text setup is verified against, before anything is
/// calculated (`text::verified_against`), is what `job.run` then does: with the setup's
/// `verify_part` the run is judged against it; without one, and with no 3D part among the
/// setup's operations, there is nothing and the run writes no G-code; with one 3D part among
/// them, that part.
#[test]
fn what_text_is_verified_against_is_read_from_the_job_as_the_run_reads_it() {
    use crate::text::VerifiedAgainst;
    use crate::text::verified_against;
    let job_of =
        |h: &MemHost| -> Value { serde_json::from_slice(&h.0.borrow()["t/job.json"]).unwrap() };
    let h = host(text(), &[("test.svg", font())]);
    let mut job = job_of(&h);
    assert_eq!(
        verified_against(&job, 0),
        Some(VerifiedAgainst::VerifyPart("plate".to_owned()))
    );
    // (`a_line_of_text_is_engraved_where_the_layout_puts_it` runs this job to a verified
    // program.)
    job["setups"][0]
        .as_object_mut()
        .unwrap()
        .remove("verify_part");
    assert_eq!(verified_against(&job, 0), Some(VerifiedAgainst::Nothing));
    h.0.borrow_mut().insert(
        "t/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    let e = run(&h, Some("fonts")).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("verify_part"), "{}", e.message);

    // A 3D operation on the plate beside the text: the setup's one 3D part.
    let mut raster = job["setups"][0]["operations"][0].clone();
    raster["id"] = json!("raster");
    raster["kind"] = json!({ "dropcutter": { "stepover": 1 } });
    raster["geometry"] = json!({ "part": "plate" });
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(raster);
    assert_eq!(
        verified_against(&job, 0),
        Some(VerifiedAgainst::OperationsPart("plate".to_owned()))
    );
    // No such setup, and no job.
    assert_eq!(verified_against(&job, 3), None);
    assert_eq!(verified_against(&json!({ "setups": 1 }), 0), None);
}
