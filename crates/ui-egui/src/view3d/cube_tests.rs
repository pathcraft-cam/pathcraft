//! M2g.11: the view cube through the harness. Each face, edge and corner, clicked by its name,
//! looks from its direction in the workpiece frame and fits; a pointer click picks what is
//! under it; the hovered one is highlighted; the banners keep out of its square.

use super::view_cube::Target;
use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use egui::accesskit::Role;
use serde_json::json;

/// The facing job of the view's tests, loaded, from the iso view.
fn loaded() -> Harness<'static, Shell> {
    let stl = crate::tests::box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl.clone());
    let shell = Shell::new(Box::new(EngineDispatch::new(host)));
    let mut h = crate::harness::harness_sized(shell, crate::harness::SIZE);
    h.state_mut()
        .call("job.open", json!({ "job": crate::tests::facing_job(&stl) }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h.run();
    h
}

/// The eye looks from `dir` within the camera's pitch limit (89.9°).
fn looks_from(h: &Harness<'_, Shell>, dir: [f64; 3]) -> bool {
    let eye = h.state().view().camera().eye_dir();
    eye.iter().zip(dir).all(|(a, b)| (a - b).abs() < 2e-3)
}

#[test]
fn every_face_edge_and_corner_looks_from_its_direction() {
    let mut h = loaded();
    for t in Target::all() {
        let name = t.name();
        // Moved away first, so each click is seen to move the camera.
        h.state_mut().view_mut().camera_mut().orbit(37.0, 11.0);
        h.state_mut().view_mut().camera_mut().target = [500.0, 500.0, 500.0];
        h.run();
        h.get_by_role_and_label(Role::Button, &name)
            .click_accesskit();
        h.run();
        assert!(
            looks_from(&h, t.dir()),
            "{name}: {:?}",
            h.state().view().camera().eye_dir()
        );
        // And fitted: the scene's centre in the middle again.
        assert!(h.state().view().camera().target[0] < 400.0, "{name}");
    }
}

#[test]
fn a_pointer_click_picks_what_is_under_it() {
    let mut h = loaded();
    // From the iso view: the names' widgets sit on their targets, where a click lands.
    for name in ["Top front", "Right", "Iso", "Top"] {
        h.state_mut()
            .view_mut()
            .camera_mut()
            .set_view(super::camera::StandardView::Iso);
        h.run();
        let t = Target::all()
            .into_iter()
            .find(|t| t.name() == name)
            .unwrap();
        h.get_by_label(name).click();
        h.run();
        assert!(looks_from(&h, t.dir()), "{name}");
    }
    // Beside the cube, in its square's corner, nothing turns.
    h.state_mut()
        .view_mut()
        .camera_mut()
        .set_view(super::camera::StandardView::Front);
    h.run();
    let before = *h.state().view().camera();
    let square = h.get_by_label(super::VIEW_CUBE).rect();
    let corner = square.left_top() + egui::vec2(3.0, 3.0);
    crate::harness::Script::new(&mut h).click_at(super::VIEW_CUBE, corner, egui::Modifiers::NONE);
    assert_eq!(h.state().view().camera().yaw, before.yaw);
    assert_eq!(h.state().view().camera().pitch, before.pitch);
}

/// The target under the pointer is the one highlighted, and its tooltip names the view.
#[test]
fn the_hovered_target_is_highlighted() {
    let mut h = loaded();
    h.get_by_label("Front").hover();
    h.run();
    assert_eq!(h.state().view().cube_hover, Some(Target([0, -1, 0])));
    h.hover_at(egui::pos2(1.0, 1.0));
    h.run();
    assert_eq!(h.state().view().cube_hover, None);
    let front = Target([0, -1, 0]).about();
    assert!(front.starts_with("Front: looks at the part from the front face (−Y)"));
}

/// A canvas too narrow for a banner beside the cube puts it under the cube, inside the canvas.
#[test]
fn banners_keep_out_of_the_cube() {
    let wide = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 600.0));
    let b = super::banner_rect(wide, 560.0);
    assert!(!b.intersects(super::triad_rect(wide)) && b.top() < 20.0 && b.width() == 560.0);
    let narrow = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(250.0, 400.0));
    let b = super::banner_rect(narrow, 560.0);
    let cube = super::triad_rect(narrow);
    assert!(b.top() > cube.bottom() && narrow.contains_rect(b), "{b:?}");
}

/// M2g.12: the arrows turn the view 90° about Z and tilt it, stopping at the top.
#[test]
fn the_arrows_turn_and_tilt_by_90_degrees() {
    let mut h = loaded();
    h.get_by_label("Front").click();
    h.run();
    h.get_by_label(super::TURN_RIGHT).click();
    h.run();
    assert!(looks_from(&h, [1.0, 0.0, 0.0]));
    h.get_by_label(super::TURN_LEFT).click();
    h.run();
    assert!(looks_from(&h, [0.0, -1.0, 0.0]));
    h.get_by_label(super::TILT_UP).click();
    h.run();
    assert!(looks_from(&h, [0.0, 0.0, 1.0]));
    // At the top a tilt up stays there; a tilt down comes back to the front.
    h.get_by_label(super::TILT_UP).click();
    h.run();
    assert!(looks_from(&h, [0.0, 0.0, 1.0]));
    h.get_by_label(super::TILT_DOWN).click();
    h.run();
    assert!(looks_from(&h, [0.0, -1.0, 0.0]));
}

/// M2g.12: the menu's Isometric, Fit all and Fit selection; Fit selection waits for a
/// selection and then fits the selected part's box.
#[test]
fn the_menu_fits_and_turns() {
    let mut h = loaded();
    let open = |h: &mut Harness<'_, Shell>| {
        h.get_by_label(super::VIEW_OPTIONS).click();
        h.run();
    };
    h.get_by_label("Front").click();
    h.run();
    open(&mut h);
    h.get_by_label(super::ISOMETRIC).click();
    h.run();
    let k = 1.0 / 3f64.sqrt();
    assert!(looks_from(&h, [k, -k, k]));
    // Zoomed far out, Fit all brings the scene back.
    h.state_mut().view_mut().camera_mut().half_height = 1e5;
    open(&mut h);
    h.get_by_label(super::FIT_ALL).click();
    h.run();
    let fitted = h.state().view().camera().half_height;
    assert!(fitted < 1e3, "{fitted}");
    open(&mut h);
    assert!(
        h.get_by_label(super::FIT_SELECTION)
            .accesskit_node()
            .is_disabled()
    );
    h.key_press(egui::Key::Escape);
    h.run();
    let super::ViewState::Ready(l) = h.state().view().state() else {
        panic!("no scene");
    };
    let part = l.parts[0].id.clone();
    // Selected in the job tree, which is the view's selection (M2g.6).
    h.get_by_label(&format!("Part {part}")).click();
    h.run();
    let b = h.state().view().selection_bounds().unwrap();
    open(&mut h);
    h.get_by_label(super::FIT_SELECTION).click();
    h.run();
    let c = h.state().view().camera();
    assert!((c.target[0] - b.center()[0]).abs() < 1e-9);
}

/// M2g.12: with animations on, a move eases from where the camera was to the target, and a
/// frame past its time ends it there.
#[test]
fn a_move_eases_to_its_target() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 1.0 / 12.0);
    let frame = |t: f64, view: &mut super::View3d| {
        let input = egui::RawInput {
            time: Some(t),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| view.step_cube_move(ui.ctx()));
        out.textures_delta.clear();
    };
    let mut view = super::View3d::new();
    let mut out = ctx.run_ui(
        egui::RawInput {
            time: Some(0.0),
            ..Default::default()
        },
        |_| {},
    );
    out.textures_delta.clear();
    view.camera_mut()
        .set_view(super::camera::StandardView::Front);
    let (yaw, pitch) = view.camera().turned(90.0, 0.0);
    view.turn_to(&ctx, yaw, pitch);
    frame(0.05, &mut view);
    let mid = view.camera().yaw;
    assert!(
        mid > -std::f64::consts::FRAC_PI_2 + 0.01 && mid < yaw - 0.01,
        "{mid}"
    );
    frame(1.0, &mut view);
    assert_eq!(view.camera().yaw, yaw);
    assert_eq!(view.cube_move, None);
}

/// M2g.13: on a canvas narrower than `COMPACT_WIDTH` the arrows and the menu show only while
/// the pointer is over the cube; hidden, they are still buttons a screen reader can press.
#[test]
fn a_narrow_canvas_shows_the_arrows_on_hover() {
    let stl = crate::tests::box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl.clone());
    let shell = Shell::new(Box::new(EngineDispatch::new(host)));
    let mut h = crate::harness::harness_sized(shell, [800.0, 600.0]);
    h.state_mut()
        .call("job.open", json!({ "job": crate::tests::facing_job(&stl) }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h.run();
    let canvas = h.state().view().canvas().unwrap();
    assert!(canvas.width() < super::COMPACT_WIDTH, "{canvas:?}");
    h.hover_at(canvas.right_bottom() - egui::vec2(10.0, 10.0));
    h.run();
    assert!(!h.state().view().cube_controls_shown());
    // Pressed by the accessibility tree while hidden: it turns all the same.
    h.get_by_label("Front").click_accesskit();
    h.run();
    h.get_by_label(super::TURN_RIGHT).click_accesskit();
    h.run();
    assert!(looks_from(&h, [1.0, 0.0, 0.0]));
    h.get_by_label("Right").hover();
    h.run();
    assert!(h.state().view().cube_controls_shown());
    // A wide canvas shows them always.
    let mut wide = loaded();
    wide.hover_at(egui::pos2(1.0, 1.0));
    wide.run();
    assert!(wide.state().view().cube_controls_shown());
}
