//! M2j.11 through the headless harness: a chamfer on a 3D part picks its band of slopes in the
//! 3D view. A click on a slope takes its whole band and a second click lets it go, the hover
//! shows the band, a face a chamfer cannot use is refused with the reason in the banner,
//! *Done* fills in the side and the width from the band where the form has none or the faces
//! changed, and the banner says when the tool does not fit the slopes' angle. The part is
//! corpus 42's block: 60 × 40 × 12 mm, its top edges bevelled 2 mm wide at 45°, the stock's
//! top at its top.

use crate::Shell;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::harness::solid_face_pos;
use crate::view3d::groups;
use crate::view3d::groups::Picking;
use crate::view3d::scene::FaceKindName;
use egui::Modifiers;
use serde_json::Value;
use serde_json::json;

const JOB: &[u8] = include_bytes!("../../../corpus/42-chamfer-picked-slopes/job.json");
const STL: &[u8] = include_bytes!("../../../corpus/42-chamfer-picked-slopes/part.stl");

/// Corpus 42 opened with its tool's angle `angle`, its chamfer selected; its selection is the
/// four bevel faces.
fn chamfer(angle: f64) -> Harness<'static, Shell> {
    chamfer_with(angle, 2.0)
}

/// [`chamfer`] with the operation's width `width`.
fn chamfer_with(angle: f64, width: f64) -> Harness<'static, Shell> {
    let mut job: Value = serde_json::from_slice(JOB).unwrap();
    job["tools"][0]["tool"]["cutter"]["angle"] = json!(angle);
    job["setups"][0]["operations"][0]["kind"]["chamfer"]["width"] = json!(width);
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        serde_json::to_vec(&job).unwrap(),
    );
    host.files.insert(
        format!("{}/w/part.stl", crate::harness::DRIVE),
        STL.to_vec(),
    );
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation chamfer");
    h
}

/// The block's bevel band and its top.
fn band_and_top(h: &Harness<'_, Shell>) -> (Vec<usize>, usize) {
    let scene = h.state().view().pick_scene().unwrap();
    let of = |kind: FaceKindName| -> Vec<usize> {
        (0..scene.face_count("finished"))
            .filter(|&f| {
                scene
                    .face_kind("finished", f)
                    .is_some_and(|k| k.kind == kind)
            })
            .collect()
    };
    let slopes = of(FaceKindName::Slope);
    let band = groups::band(scene, "finished", slopes[0]);
    (band, of(FaceKindName::Floor)[0])
}

fn chosen(h: &Harness<'_, Shell>) -> Vec<usize> {
    h.state().geometry_mode().unwrap().chosen.clone()
}

fn click_face(s: &mut Script<'_, '_>, face: usize) {
    let pos = solid_face_pos(s.h.state_mut(), "finished", face)
        .unwrap_or_else(|| panic!("face {} is not in front", face + 1));
    s.click_at("click a face in the 3D view", pos, Modifiers::NONE);
}

fn op(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap()["setups"][0]["operations"][0].clone()
}

/// A chamfer on a 3D part picks faces, starting with its four bevels, which are one band.
#[test]
fn a_chamfer_on_a_3d_part_picks_its_band() {
    let mut h = chamfer(90.0);
    let (band, _) = band_and_top(&h);
    assert_eq!(band.len(), 4);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert!(m.picking == Picking::Chamfer && m.faces.is_some());
    assert_eq!(m.chosen, band);
    s.h.get_by_label("Click faces to add or remove them");
}

/// A click on a bevel lets its chosen band go, a second takes the whole band back, and the
/// hover shows the band; the top, a floor, is refused with the reason.
#[test]
fn a_click_on_a_slope_picks_its_band_and_the_top_is_refused() {
    let mut h = chamfer(90.0);
    let (band, top) = band_and_top(&h);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let front = *band
        .iter()
        .find(|&&f| solid_face_pos(s.h.state_mut(), "finished", f).is_some())
        .expect("a bevel in front");
    click_face(&mut s, front);
    assert_eq!(chosen(s.h), [] as [usize; 0]);
    click_face(&mut s, front);
    assert_eq!(chosen(s.h), band);
    let c = s.shell().view().choosing().cloned().unwrap();
    let scene = s.shell().view().pick_scene().unwrap().clone();
    assert_eq!(c.picking.group(&scene, "finished", front), Ok(band.clone()));
    click_face(&mut s, top);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(m.chosen, band, "nothing changed");
    let why = m.refused.clone().unwrap();
    assert!(
        why.contains(&format!("Face {} is a floor", top + 1))
            && why.contains("a chamfer takes a band of slopes"),
        "{why}"
    );
    s.h.get_by_label(&why);
}

/// *Done* fills in what the form leaves out and keeps what it has: the band gives the side
/// (outside, round the block) and the width (2 mm); a width cleared is filled in, a width
/// typed in stays on a plain *Done*. The job's width is 1.5 here, half the bevel.
#[test]
fn done_fills_in_the_side_and_the_width() {
    let mut h = chamfer_with(90.0, 1.5);
    let mut s = Script::new(&mut h);
    let scene = s.shell().view().pick_scene().unwrap().clone();
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    let (side, width) = m.chamfer_values(&scene).unwrap();
    assert_eq!(side, "outside");
    assert!((width - 2.0).abs() < 1e-9, "{width}");
    s.click(DONE);
    assert_eq!(op(s.h)["kind"]["chamfer"]["width"], json!(1.5), "kept");
    // Cleared, the width is the band's.
    s.type_into("Bevel width (mm)", "");
    s.click(SELECT_GEOMETRY);
    s.click(DONE);
    s.click("Apply operation");
    assert_eq!(op(s.h)["kind"]["chamfer"]["width"], json!(2.0));
    assert_ne!(op(s.h)["kind"]["chamfer"]["side"], json!("inside"));
    // A width typed in stays on a plain Done.
    s.type_into("Bevel width (mm)", "1");
    s.click("Apply operation");
    s.click(SELECT_GEOMETRY);
    s.click(DONE);
    assert!(s.h.query_by_label(crate::editors::UNSAVED).is_none());
    assert_eq!(op(s.h)["kind"]["chamfer"]["width"], json!(1.0));
}

/// The banner says when the tool does not fit the slopes: a 60° mill on 45° bevels (its flank
/// 30° from the axis) leaves material, which Calculate warns of; the job's 90° mill fits.
#[test]
fn a_tool_that_does_not_fit_the_slopes_is_said() {
    let mut h = chamfer(90.0);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let scene = s.shell().view().pick_scene().unwrap().clone();
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(m.angle_note(&scene, Some(45.0)), None);
    let none = m.angle_note(&scene, None).unwrap();
    assert!(
        none.contains("choose a chamfer mill or a V-bit of 90°"),
        "{none}"
    );
    let mut h = chamfer(60.0);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let scene = s.shell().view().pick_scene().unwrap().clone();
    let m = s.shell().geometry_mode().cloned().unwrap();
    let note = m.angle_note(&scene, Some(30.0)).unwrap();
    assert!(
        note.contains("45°") && note.contains("30°") && note.contains("a 60° tool"),
        "{note}"
    );
    s.h.get_by_label(&note);
    // While edges are chosen (M2j.17) the chosen indices are edges, no slopes: the same
    // indices say nothing of the tool.
    let mut on_edges = m.clone();
    on_edges.edges = true;
    assert_eq!(on_edges.angle_note(&scene, Some(30.0)), None);
    assert_eq!(on_edges.angle_note(&scene, None), None);
}
