//! M5.20: nesting in the UI (`crate::nest`). *Nest parts…* opens the nesting editor of the
//! active setup; its *Nest* runs one `job.nest` with the copies, turns, gap, attempts and seed
//! typed (only what changed), the instances then show in the 3D view, each picked by its id;
//! one *Undo* takes the whole nest back. `does_not_fit` is in the Messages tab like any error;
//! the command runs off the UI thread, and its *Cancel* changes nothing.

use crate::Selection;
use crate::Shell;
use crate::bottom_tests::Files;
use crate::bottom_tests::click;
use crate::bottom_tests::open;
use crate::bottom_tests::ui;
use crate::busy::CANCEL;
use crate::busy_tests::deferred_ui;
use crate::busy_tests::disabled;
use crate::busy_tests::finish;
use crate::busy_tests::press;
use crate::harness::Harness;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::messages::code;
use crate::nest::*;
use crate::view3d::pick::Picked;
use serde_json::Value;
use serde_json::json;

const PLATE_DXF: &[u8] = include_bytes!("../../../corpus/21-nest-sheet/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/21-nest-sheet/part.stl");

fn files() -> Files {
    Files::with(&[
        (crate::abs!("/w/plate.dxf"), PLATE_DXF),
        (crate::abs!("/w/block.stl"), BLOCK_STL),
    ])
}

/// A sheet 140 × 90 × 6 mm with the corpus sheet's plate (36 × 24 mm, profiled outside 3 mm
/// deep with a 6 mm end mill) and its block (22 × 14 × 6 mm), nothing nested yet.
fn sheet_job() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "sheet" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [
            { "id": "plate",
              "source": { "path": crate::abs!("/w/plate.dxf"), "sha256": pathcraft_engine::sha256::hex(PLATE_DXF), "format": "dxf" },
              "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 6]] },
            { "id": "block",
              "source": { "path": crate::abs!("/w/block.stl"), "sha256": pathcraft_engine::sha256::hex(BLOCK_STL), "format": "stl" } }
        ],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [140, 90, 6] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "profile", "tool": "flat6", "kind": { "profile": {} },
                "geometry": { "part": "plate" },
                "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                "heights": { "bottom": -3 }
            }]
        }]
    })
}

/// The shell with the sheet job open and its nesting editor shown.
fn nest_editor(files: &Files) -> Harness<'static, Shell> {
    let mut h = ui(files);
    open(&mut h, sheet_job());
    click(&mut h, "Geometry");
    click(&mut h, NEST);
    h
}

/// The text of the nesting editor's field at `ptr`.
fn field(h: &Harness<'_, Shell>, ptr: &str) -> Option<String> {
    h.state()
        .ws
        .forms
        .get(&form_key("top"))?
        .values
        .get(ptr)
        .cloned()
}

fn job(h: &Harness<'_, Shell>) -> Value {
    h.state().job().cloned().unwrap_or_default()
}

/// The params of the last `job.nest` the shell ran.
fn nest_params(h: &Harness<'_, Shell>) -> Value {
    h.state()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "job.nest")
        .map(|r| r.params.clone())
        .unwrap_or_default()
}

fn messages(h: &Harness<'_, Shell>, code: &str) -> Vec<String> {
    h.state()
        .messages()
        .current()
        .iter()
        .filter(|m| m.code == code)
        .map(|m| m.text.clone())
        .collect()
}

/// *Nest parts…* is the Geometry tab's, opens the editor and runs nothing; the editor starts
/// from the job (a machined part 1 copy, the others 0, no turns, the default gap); *Nest* sends
/// one `job.nest` with what was typed, the placements, gap and turns land in the job as one
/// undo step, the instances show in the 3D view, and one *Undo* takes all of it back.
#[test]
fn nest_places_copies_in_one_step_that_undo_takes_back() {
    let files = files();
    let mut h = nest_editor(&files);
    assert_eq!(*h.state().selection(), Selection::Nest("top".into()));
    h.get_by_label("Inspector: Nest parts");
    assert!(h.state().log().iter().all(|r| r.id != "job.nest"));
    let before = job(&h);
    assert_eq!(field(&h, "/copies/plate"), Some("1".into()));
    assert_eq!(field(&h, "/copies/block"), Some("0".into()));

    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "4");
    s.type_into("Copies of block", "2");
    s.type_into("Turns of plate", "0, 180");
    s.type_into("Gap (mm)", "2");
    s.type_into("Seed", "7");
    s.click(APPLY);
    let p = nest_params(&h);
    assert_eq!(
        p,
        json!({
            "session": true, "setup": "top", "gap": 2.0, "seed": 7,
            "parts": [
                { "part": "plate", "copies": 4, "rotations": [0.0, 180.0] },
                { "part": "block", "copies": 2 }
            ]
        })
    );
    let after = job(&h);
    let inst = after["setups"][0]["nesting"]["instances"]
        .as_array()
        .unwrap();
    assert_eq!(inst.len(), 6);
    assert_eq!(after["setups"][0]["nesting"]["gap"], json!(2.0));
    assert_eq!(after["parts"][0]["nest_rotations"], json!([0.0, 180.0]));
    let placed = messages(&h, code::NESTED);
    assert_eq!(placed.len(), 1, "{placed:?}");
    assert!(placed[0].starts_with("Placed 6 copies"), "{placed:?}");
    assert!(placed[0].contains("at least 8 mm apart"), "{placed:?}");
    // The editor stays, read again from the job: 4 and 2 copies now.
    assert_eq!(*h.state().selection(), Selection::Nest("top".into()));
    assert_eq!(field(&h, "/copies/block"), Some("2".into()));

    // Every instance is in the 3D view, each with its own run and box.
    h.run();
    let scene = h.state().view().pick_scene().unwrap();
    let ids: Vec<&str> = scene.instances().iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "block-1", "block-2", "plate-1", "plate-2", "plate-3", "plate-4"
        ]
    );

    // One undo takes the placements, the gap and the turns back.
    click(&mut h, "Job");
    click(&mut h, "Undo");
    assert_eq!(job(&h), before);
    h.run();
    assert!(
        h.state()
            .view()
            .pick_scene()
            .unwrap()
            .instances()
            .is_empty()
    );
}

/// A click on an instance in the 3D view picks it by its id: the hover label and the
/// inspector's picks name it, its part is selected, and its box is outlined.
#[test]
fn an_instance_is_picked_by_its_id() {
    let files = files();
    let mut h = nest_editor(&files);
    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "3");
    s.click(APPLY);
    click(&mut h, "Top");
    h.run();
    let scene = h.state().view().pick_scene().unwrap();
    let second = scene
        .instances()
        .iter()
        .find(|i| i.id == "plate-2")
        .unwrap()
        .clone();
    // The first curve of the second plate is its run's first.
    let pos = crate::harness::contour_pos(h.state(), "plate", second.first).unwrap();
    let mut s = Script::new(&mut h);
    s.click_at("click the second plate", pos, egui::Modifiers::NONE);
    let sel = h.state().view().selection().clone();
    assert_eq!(sel.instance, Some(("plate".into(), "plate-2".into())));
    assert_eq!(*h.state().selection(), Selection::Part("plate".into()));
    h.get_by_label("Instance plate-2 of plate");
    let picked = Picked::Instance {
        part: "plate".into(),
        instance: "plate-2".into(),
    };
    assert_eq!(picked.describe(), "Instance plate-2 of plate");
    assert_eq!(
        h.state()
            .view()
            .pick_scene()
            .unwrap()
            .outline(&picked)
            .len(),
        12
    );
    // Picks run no command.
    assert!(
        h.state()
            .log()
            .iter()
            .rev()
            .take_while(|r| r.id != "job.nest")
            .all(|r| r.id == "view.scene" || r.id == "job.get")
    );
}

/// More copies than the stock holds: `does_not_fit` names them in the Messages tab, and the job
/// is as it was. Turns that are no numbers send nothing.
#[test]
fn errors_are_shown_and_nothing_is_stored() {
    let files = files();
    let mut h = nest_editor(&files);
    let before = job(&h);
    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "40");
    s.type_into("Attempts", "2");
    s.click(APPLY);
    let e = messages(&h, "does_not_fit");
    assert!(!e.is_empty(), "{:?}", h.state().problem_lines());
    assert!(e[0].contains("(part `plate`)"), "{e:?}");
    assert_eq!(job(&h), before);
    assert_eq!(nest_params(&h)["budget"], json!(2));

    let n = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "2");
    s.type_into("Turns of plate", "0, quarter");
    s.click(APPLY);
    assert_eq!(h.state().log().len(), n, "nothing is sent");
    let e = messages(&h, code::INVALID_FIELD);
    assert!(
        e.iter()
            .any(|m| m.contains("Turns of plate: `quarter` is no number")),
        "{e:?}"
    );
}

/// *Nest parts…* says why it cannot run: no job, a job without a part.
#[test]
fn the_ribbon_button_says_why_it_is_disabled() {
    let files = files();
    let mut h = ui(&files);
    click(&mut h, "Geometry");
    assert!(disabled(&h, NEST));
    assert_eq!(h.state().nest_why_not(), Err("Open a job first".to_owned()));
    let mut j = sheet_job();
    j["parts"] = json!([]);
    j["setups"][0]["operations"] = json!([]);
    open(&mut h, j);
    assert_eq!(
        h.state().nest_why_not(),
        Err("Import a part first".to_owned())
    );
    let mut h = ui(&files);
    open(&mut h, sheet_job());
    click(&mut h, "Geometry");
    assert_eq!(h.state().nest_why_not(), Ok("top".to_owned()));
    assert!(!disabled(&h, NEST));
}

/// `job.nest` runs off the UI thread: the overlay says what runs, *Cancel* stops it, and the
/// job and its layout stay as they were.
#[test]
fn nesting_runs_off_the_ui_thread_and_cancel_changes_nothing() {
    let files = files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, sheet_job());
    let before = job(&h);
    press(&mut h, "Geometry");
    press(&mut h, NEST);
    h.run();
    press(&mut h, APPLY);
    assert!(h.state().busy());
    h.get_by_label("Nesting 1 copies…");
    assert!(!disabled(&h, CANCEL));
    press(&mut h, CANCEL);
    assert_eq!(gate.0.borrow().cancels, ["job.nest"]);
    assert_eq!(finish(&mut h, &gate), ["job.nest"]);
    assert_eq!(job(&h), before);
    let notes = messages(&h, pathcraft_engine::code::CANCELLED);
    assert!(
        notes
            .iter()
            .any(|m| m.starts_with("Nesting cancelled: the copies on the stock")),
        "{notes:?}"
    );
}

#[test]
fn turns_read_as_numbers_and_nothing_else() {
    assert_eq!(
        parse_turns("0, 90 180;270"),
        Ok(vec![0.0, 90.0, 180.0, 270.0])
    );
    assert_eq!(parse_turns(""), Ok(vec![]));
    assert!(parse_turns("0, NaN").is_err());
    assert!(parse_turns("0, inf").is_err());
    assert!(parse_turns("0, 1e400").is_err());
    assert_eq!(
        crate::view3d::scene::MAX_INSTANCES,
        pathcraft_job::MAX_INSTANCES
    );
}

/// The editor's values come from the job: instances counted per part, a machined part without
/// instances 1, the gap and turns as stored; unchanged turns and gap are not sent again.
#[test]
fn the_editor_starts_from_the_job_and_sends_only_changes() {
    let mut j = sheet_job();
    j["parts"][0]["nest_rotations"] = json!([0, 180]);
    j["setups"][0]["nesting"] = json!({ "gap": 3, "instances": [
        { "id": "a", "part": "block" }, { "id": "b", "part": "block" }
    ] });
    let src = source(&j, 0);
    assert_eq!(
        src,
        json!({
            "copies": { "plate": 1, "block": 2 },
            "turns": { "plate": "0, 180", "block": "" },
            "gap": 3
        })
    );
    let params = super::nest_params(&j, 0, &["plate".into(), "block".into()], &src, &src).unwrap();
    assert_eq!(
        params,
        json!({ "session": true, "setup": "top", "parts": [
            { "part": "plate", "copies": 1 }, { "part": "block", "copies": 2 }
        ] })
    );
    // 0 copies of a part on the sheet, or of one the setup machines: sent as 0, so that
    // `job.nest` places none (the machined plate stays where it lies).
    let both = ["plate".to_owned(), "block".to_owned()];
    let mut v = src.clone();
    v["copies"]["block"] = json!(0);
    let p = super::nest_params(&j, 0, &both, &src, &v).unwrap();
    assert_eq!(
        p["parts"],
        json!([{ "part": "plate", "copies": 1 }, { "part": "block", "copies": 0 }])
    );
    v["copies"]["block"] = json!(2);
    v["copies"]["plate"] = json!(0);
    let p = super::nest_params(&j, 0, &both, &src, &v).unwrap();
    assert_eq!(
        p["parts"],
        json!([{ "part": "plate", "copies": 0 }, { "part": "block", "copies": 2 }])
    );
    // A part neither machined nor on the sheet with 0 copies is left out; no copy at all is an
    // error.
    let k = sheet_job();
    let src = source(&k, 0);
    let p = super::nest_params(&k, 0, &both, &src, &src).unwrap();
    assert_eq!(p["parts"], json!([{ "part": "plate", "copies": 1 }]));
    let mut v = src.clone();
    v["copies"]["plate"] = json!(0);
    assert!(super::nest_params(&k, 0, &both, &src, &v).is_err());
}

/// "Copies of plate: 0" with the plate machined: it gets no copy, stays where it lies (the
/// blocks packed around it), and the message names the parts.
#[test]
fn zero_copies_of_a_machined_part_leave_it_where_it_lies() {
    let files = files();
    let mut h = nest_editor(&files);
    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "0");
    s.type_into("Copies of block", "2");
    s.click(APPLY);
    assert_eq!(
        nest_params(&h)["parts"],
        json!([{ "part": "plate", "copies": 0 }, { "part": "block", "copies": 2 }])
    );
    let after = job(&h);
    let inst = after["setups"][0]["nesting"]["instances"]
        .as_array()
        .unwrap();
    assert_eq!(inst.len(), 2, "{inst:?}");
    assert!(inst.iter().all(|i| i["part"] == json!("block")), "{inst:?}");
    let placed = messages(&h, code::NESTED);
    assert_eq!(placed.len(), 1, "{:?}", h.state().problem_lines());
    assert!(
        placed[0].starts_with("Placed 2 copies (2 of block) on the stock"),
        "{placed:?}"
    );
    assert!(
        placed[0].contains("plate has no copy and is machined where it lies"),
        "{placed:?}"
    );
}

/// Keep-outs and flaws in the editor (M2n.6): a rectangle typed into the empty row is sent with
/// *Nest* and stored with the placements, the copies keep clear of it, and the editor then
/// shows it with a new empty row; a row emptied removes its region; untouched regions are not
/// sent again.
#[test]
fn a_nest_avoids_a_keep_out_and_a_flaw_typed_in_the_editor() {
    let files = files();
    let mut h = nest_editor(&files);
    let x = |one: &str, i: usize, end: &str| format!("{} {end}", region_label("X", one, i));
    let y = |one: &str, i: usize, end: &str| format!("{} {end}", region_label("Y", one, i));
    let mut s = Script::new(&mut h);
    s.type_into("Copies of plate", "4");
    s.type_into("Seed", "7");
    // A keep-out across the sheet's middle, a flaw in its front left corner.
    s.type_into(&region_name_label("keep-out", 0), "rail");
    for (label, text) in [
        (x("keep-out", 0, "min"), "60"),
        (x("keep-out", 0, "max"), "80"),
        (y("keep-out", 0, "min"), "0"),
        (y("keep-out", 0, "max"), "90"),
        (x("flaw", 0, "min"), "0"),
        (x("flaw", 0, "max"), "10"),
        (y("flaw", 0, "min"), "0"),
        (y("flaw", 0, "max"), "10"),
    ] {
        s.type_into(&label, text);
    }
    s.click(APPLY);
    let rail = json!({ "name": "rail", "shape": { "box": { "min": [60.0, 0.0, 0.0], "max": [80.0, 90.0, 6.0] } } });
    let knot = json!({ "shape": { "box": { "min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 6.0] } } });
    let p = nest_params(&h);
    assert_eq!(p["keep_outs"], json!([rail]));
    assert_eq!(p["flaws"], json!([knot]));
    let nesting = job(&h)["setups"][0]["nesting"].clone();
    assert_eq!(nesting["keep_outs"], json!([rail]));
    assert_eq!(nesting["flaws"], json!([knot]));
    // Every copy of the 36 × 24 mm plate lies clear of both by the 6 mm tool.
    let placed = nesting["instances"].as_array().unwrap();
    assert_eq!(placed.len(), 4);
    for i in placed {
        let off = |k: usize| i["placement"]["offset"][k].as_f64().unwrap_or(0.0);
        let quarter = i["placement"]["rotation_deg"].as_f64().unwrap_or(0.0) / 90.0;
        let (w, d) = if quarter.rem_euclid(2.0) == 0.0 {
            (36.0, 24.0)
        } else {
            (24.0, 36.0)
        };
        // The plate is drawn from its corner; a turn about the origin moves that corner.
        let (x0, y0) = match quarter.rem_euclid(4.0) as u8 {
            0 => (off(0), off(1)),
            1 => (off(0) - w, off(1)),
            2 => (off(0) - w, off(1) - d),
            _ => (off(0), off(1) - d),
        };
        let clear = |r: [f64; 4]| {
            x0 >= r[2] + 6.0 - 1e-6
                || x0 + w <= r[0] - 6.0 + 1e-6
                || y0 >= r[3] + 6.0 - 1e-6
                || y0 + d <= r[1] - 6.0 + 1e-6
        };
        assert!(clear([60.0, 0.0, 80.0, 90.0]), "{i} lies on the keep-out");
        assert!(
            clear([0.0, 0.0, 10.0, 10.0]) || {
                // Diagonally past the flaw's corner counts as clear too.
                let dx = (x0 - 10.0).max(0.0);
                let dy = (y0 - 10.0).max(0.0);
                (dx * dx + dy * dy).sqrt() >= 6.0 - 1e-6
            },
            "{i} lies on the flaw"
        );
    }
    // The editor shows them, each with a new empty row after it.
    assert_eq!(field(&h, "/keep_outs/r0/name"), Some("rail".into()));
    assert_eq!(field(&h, "/keep_outs/r0/x/1"), Some("80".into()));
    h.get_by_label(&x("keep-out", 1, "min"));
    // Nested again untouched: neither list is sent. The flaw's row emptied: the flaws are
    // sent without it, the keep-outs not at all.
    let mut s = Script::new(&mut h);
    s.click(APPLY);
    let p = nest_params(&h);
    assert_eq!(p.get("keep_outs"), None);
    assert_eq!(p.get("flaws"), None);
    let mut s = Script::new(&mut h);
    for label in [
        x("flaw", 0, "min"),
        x("flaw", 0, "max"),
        y("flaw", 0, "min"),
        y("flaw", 0, "max"),
    ] {
        // Twice: the row moves when its first part changes (its "Changed" note), and the
        // harness's first click on the second part then lands where it was.
        s.type_into(&label, "");
        s.type_into(&label, "");
    }
    s.click(APPLY);
    let p = nest_params(&h);
    assert_eq!(p.get("keep_outs"), None);
    assert_eq!(p["flaws"], json!([]));
    let nesting = job(&h)["setups"][0]["nesting"].clone();
    assert_eq!(nesting.get("flaws"), None);
    assert_eq!(nesting["keep_outs"], json!([rail]));
}

/// A region with half an extent sends nothing and says which field is missing.
#[test]
fn a_region_half_typed_sends_nothing() {
    let files = files();
    let mut h = nest_editor(&files);
    let mut s = Script::new(&mut h);
    s.type_into(&format!("{} min", region_label("X", "flaw", 0)), "5");
    s.type_into(&format!("{} max", region_label("X", "flaw", 0)), "9");
    s.click(APPLY);
    assert!(h.state().log().iter().all(|r| r.id != "job.nest"));
    let said = messages(&h, code::INVALID_FIELD);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("flaw 1"), "{said:?}");
}
