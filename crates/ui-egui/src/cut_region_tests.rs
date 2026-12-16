//! M2d.2 through the headless harness: while an operation's contours are chosen, the 3D view
//! shades the area it would cut, read with `op.region` once per change of the choice, and a
//! failure is a note in the mode's banner while the mode goes on.

use crate::Shell;
use crate::actions::CUT_REGION;
use crate::geometry_mode::CANCEL;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::view3d::region::CutRegion;
use crate::view3d::region::RegionKind;
use egui::Modifiers;
use serde_json::Value;
use serde_json::json;

/// Two pockets of one drawing: contour 1 a 60 × 40 mm rectangle with 5 mm radii, contour 2 a
/// 20 mm circle in its middle; `outer` pockets the rectangle.
const NESTED_JOB: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/job.json");
const NESTED_DXF: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/part.dxf");

fn nested_with(job: &Value) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        serde_json::to_vec(job).unwrap(),
    );
    host.files
        .insert(crate::abs!("/w/part.dxf").into(), NESTED_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation outer");
    h
}

fn nested() -> Value {
    serde_json::from_slice(NESTED_JOB).unwrap()
}

/// The params of every `op.region` run so far.
fn region_calls(h: &Harness<'_, Shell>) -> Vec<Value> {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == CUT_REGION)
        .map(|r| r.params.clone())
        .collect()
}

fn click_contour(s: &mut Script<'_, '_>, curve: usize) {
    let pos = crate::harness::contour_pos(s.shell(), "plate", curve).unwrap();
    s.click_at("click a contour in the 3D view", pos, Modifiers::NONE);
}

/// The area the view's triangles cover, mm².
fn shaded_area(r: &CutRegion) -> f64 {
    r.triangles
        .iter()
        .map(|[a, b, c]| {
            ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
        })
        .sum()
}

#[test]
fn choosing_reads_the_cut_region_once_per_change_with_the_chosen_contours() {
    let mut h = nested_with(&nested());
    let mut s = Script::new(&mut h);
    assert!(region_calls(s.h).is_empty());
    s.click(SELECT_GEOMETRY);
    // Entering the mode: one read, of the operation as it would be with the rectangle.
    let calls = region_calls(s.h);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["session"], json!(true));
    assert_eq!(calls[0]["setup"], json!("top"));
    assert_eq!(calls[0]["op"]["id"], json!("outer"));
    assert_eq!(
        calls[0]["op"]["geometry"]["select"],
        json!({ "curves": [0] })
    );
    let r = s.shell().view().cut_region().cloned().unwrap();
    assert_eq!(r.kind, RegionKind::Cleared);
    // A 60 × 40 mm pocket with 5 mm radii (the 6 mm tool reaches every corner).
    let pi = std::f64::consts::PI;
    let rect = 60.0 * 40.0 - (4.0 - pi) * 25.0;
    assert!((shaded_area(&r) - rect).abs() < 1.0, "{}", shaded_area(&r));
    // Frames, hovering and clicks beside the contours change nothing: no read.
    s.h.run();
    let empty = crate::harness::empty_view_pos(s.shell()).unwrap();
    s.hover_at("hover beside", empty);
    s.click_at("click beside the contours", empty, Modifiers::NONE);
    assert_eq!(region_calls(s.h).len(), 1);
    // The circle added: one more read, and the shaded area is the rectangle less the island.
    click_contour(&mut s, 1);
    let calls = region_calls(s.h);
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[1]["op"]["geometry"]["select"],
        json!({ "curves": [0, 1] })
    );
    let r = s.shell().view().cut_region().cloned().unwrap();
    let island = rect - pi * 100.0;
    assert!(
        (shaded_area(&r) - island).abs() < 1.0,
        "{}",
        shaded_area(&r)
    );
    // The rectangle removed: the circle's disc.
    click_contour(&mut s, 0);
    assert_eq!(region_calls(s.h).len(), 3);
    let r = s.shell().view().cut_region().cloned().unwrap();
    assert!((shaded_area(&r) - pi * 100.0).abs() < 1.0);
    // Nothing chosen asks for nothing and shades nothing.
    click_contour(&mut s, 1);
    assert_eq!(region_calls(s.h).len(), 3);
    assert!(s.shell().view().cut_region().is_none());
    assert!(s.shell().geometry_mode().unwrap().region_note.is_none());
    // Every read changed nothing: no edit, the form as it was.
    assert!(!unsaved(s.h));
    // Ending the mode takes the area away.
    click_contour(&mut s, 0);
    assert!(s.shell().view().cut_region().is_some());
    s.click(CANCEL);
    assert!(s.shell().view().cut_region().is_none());
}

#[test]
fn the_region_follows_the_editors_values_not_applied_yet() {
    let mut h = nested_with(&nested());
    let mut s = Script::new(&mut h);
    // An allowance typed into the form and not applied moves the area's walls.
    s.click("Advanced operation fields");
    s.type_into("Allowance XY (mm)", "1");
    s.click(SELECT_GEOMETRY);
    let calls = region_calls(s.h);
    assert_eq!(calls[0]["op"]["heights"]["allowance_xy"], json!(1.0));
    // The rectangle less 1 mm all round.
    let r = s.shell().view().cut_region().cloned().unwrap();
    let pi = std::f64::consts::PI;
    let want = 58.0 * 38.0 - (4.0 - pi) * 16.0;
    assert!((shaded_area(&r) - want).abs() < 1.0, "{}", shaded_area(&r));
    s.click(DONE);
}

#[test]
fn a_profiles_band_is_shaded_in_its_own_tint_on_its_side() {
    let mut job = nested();
    job["setups"][0]["operations"][0]["kind"] = json!({ "profile": { "side": "inside" } });
    let mut h = nested_with(&job);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let r = s.shell().view().cut_region().cloned().unwrap();
    assert_eq!(r.kind, RegionKind::Band);
    assert_eq!(r.side.as_deref(), Some("inside"));
    // Inside the rectangle, a band as wide as the tool: about the perimeter times 6 mm.
    let a = shaded_area(&r);
    assert!(a > 150.0 * 6.0 && a < 200.0 * 6.0, "{a}");
    // Every point of the band lies inside the rectangle (10..70, 10..50 on the stock).
    assert!(r.triangles.iter().flatten().all(|p| {
        (9.99..=70.01).contains(&p[0]) && (9.99..=50.01).contains(&p[1]) && p[2] == -3.0
    }));
}

#[test]
fn a_failure_is_a_note_in_the_banner_and_the_mode_goes_on() {
    // The pocket's tool a ball end mill: its calculation would refuse it, so does the region.
    let mut job = nested();
    job["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 6 });
    let mut h = nested_with(&job);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    assert_eq!(region_calls(s.h).len(), 1);
    assert!(s.shell().view().cut_region().is_none());
    let note = s
        .shell()
        .geometry_mode()
        .unwrap()
        .region_note
        .clone()
        .unwrap();
    assert!(note.starts_with("No cut region:"), "{note}");
    assert!(note.contains("flat end mill"), "{note}");
    s.h.get_by_label(&note);
    // The mode goes on: a click still chooses, and asks again.
    click_contour(&mut s, 1);
    assert_eq!(s.shell().geometry_mode().unwrap().chosen, vec![0usize, 1]);
    assert_eq!(region_calls(s.h).len(), 2);
    s.click(DONE);
    assert!(unsaved(s.h));
}

#[test]
fn what_is_left_uncut_is_a_note_too() {
    // A tool wider than the circle's 20 mm: the circle is not cut.
    let mut job = nested();
    job["tools"][0]["tool"]["cutter"] = json!({ "kind": "flat", "d": 21 });
    job["tools"][0]["tool"]["shank_d"] = json!(21);
    let mut h = nested_with(&job);
    let mut s = Script::new(&mut h);
    s.click("Operation inner");
    s.click(SELECT_GEOMETRY);
    let note = s
        .shell()
        .geometry_mode()
        .unwrap()
        .region_note
        .clone()
        .unwrap();
    assert!(note.contains("narrower than the tool"), "{note}");
    s.h.get_by_label(&note);
}

/// The decoder refuses what it cannot draw, never a panic or a partial area.
#[test]
fn a_bad_region_does_not_decode() {
    let good = json!({
        "kind": "pocket", "axis": [0.0, 0.0, 1.0], "z": -3.0, "tool_diameter": 6.0,
        "areas": [{ "outer": [[0, 0], [10, 0], [10, 10], [0, 10]], "holes": [] }],
        "holes": [{ "curve": 0, "at": [5, 5], "diameter": 6 }]
    });
    let r = CutRegion::from_value(&good).unwrap();
    assert_eq!(r.triangles.len(), 2 + crate::view3d::region::DISC_SEGMENTS);
    for (pointer, bad) in [
        ("/axis", json!([1.0, 0.0, 0.0])),
        ("/z", json!("x")),
        ("/tool_diameter", json!(0)),
        ("/kind", json!("facing")),
        ("/areas/0/outer", json!([[0, 0], [1, 1]])),
        ("/areas/0/outer/1/0", json!(null)),
        ("/holes/0/at", json!([1])),
    ] {
        let mut v = good.clone();
        *v.pointer_mut(pointer).unwrap() = bad;
        assert!(CutRegion::from_value(&v).is_err(), "{pointer}");
    }
    assert!(CutRegion::from_value(&Value::Null).is_err());
}

/// Whether the operation editor's footer says it has unsaved changes (M2d.5: the footer is the
/// one place for the editor's state).
fn unsaved(h: &Harness<'_, Shell>) -> bool {
    h.query_by_label(crate::editors::UNSAVED).is_some()
}

/// Thread milling (M5.45): an M21 × 1 thread in the drawing's 20 mm circle shades the ring the
/// thread is cut in, from the hole's wall out to the major diameter, in the cleared area's tint;
/// the circle is picked as a circle, as a drill's.
#[test]
fn a_threads_ring_is_shaded_at_its_circle() {
    let mut job = nested();
    let mut mill = job["tools"][0].clone();
    mill["id"] = json!("tm");
    mill["tool"]["number"] = json!(2);
    mill["tool"]["cutter"] = json!({ "kind": "thread_mill", "d": 4.8,
        "form_angle": 60, "crest_flat": 0.125, "teeth": 1, "neck_d": 3.4, "neck_len": 12 });
    mill["tool"]["center_cutting"] = json!(false);
    mill["tool"]["max_ramp_angle"] = json!(30);
    job["tools"].as_array_mut().unwrap().push(mill);
    let op = &mut job["setups"][0]["operations"][0];
    op["tool"] = json!("tm");
    if let Some(l) = op.get_mut("linking").and_then(Value::as_object_mut) {
        l.remove("entry");
    }
    op["kind"] = json!({ "thread": { "major_d": 21, "pitch": 1 } });
    op["geometry"]["select"] = json!({ "curves": [1] });
    op["heights"] = json!({ "bottom": -3 });
    let mut h = nested_with(&job);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    assert_eq!(
        s.shell().geometry_mode().unwrap().region_note,
        None,
        "{:?}",
        s.shell().problem_lines()
    );
    let r = s.shell().view().cut_region().cloned().unwrap();
    assert_eq!(r.kind, RegionKind::Cleared);
    let want = std::f64::consts::PI * (10.5 * 10.5 - 10.0 * 10.0);
    let a = shaded_area(&r);
    assert!((a - want).abs() < 0.05 * want, "{a} {want}");
    // The ring lies around the circle at the middle of the stock (40, 30), at the bottom.
    assert!(r.triangles.iter().flatten().all(|p| {
        let (dx, dy) = (p[0] - 40.0, p[1] - 30.0);
        let d = (dx * dx + dy * dy).sqrt();
        (9.9..=10.6).contains(&d) && p[2] == -3.0
    }));
}
