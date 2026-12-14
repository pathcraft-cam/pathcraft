//! Tests of the tool drawing on the screen (M2i.4): its nodes, the highlight both ways, the
//! refusal and the notes, in a headless egui.

use super::tests::kinds;
use super::tests::tool;
use super::widget;
use super::widget::Frame;
use super::*;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::units::Units;
use egui::accesskit::Toggled;

type Hovered = Option<&'static str>;

/// The drawing of `d` alone in a window `size` points large, the dimension of `lit`
/// highlighted; the harness's state is the field of the dimension under the pointer.
fn shown_at(d: Result<Drawing, String>, lit: Hovered, size: [f32; 2]) -> Harness<'static, Hovered> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(
            move |ui: &mut egui::Ui, hovered: &mut Hovered| {
                *hovered = widget::show(ui, &d, Units::Mm, lit).hovered;
            },
            None,
        );
    crate::apply_style(&h.ctx);
    h.run();
    h
}

fn shown(d: Result<Drawing, String>, lit: Hovered) -> Harness<'static, Hovered> {
    shown_at(d, lit, [340.0, 420.0])
}

fn lit(h: &Harness<'_, Hovered>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
}

#[test]
fn every_kind_is_drawn_with_a_node_for_each_dimension() {
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let h = shown(Ok(d.clone()), None);
        let picture = h.get_by_label(widget::PICTURE).rect();
        assert_eq!(picture.height(), widget::HEIGHT, "{name}");
        for dim in &d.dims {
            let label = widget::node_name(dim, Units::Mm);
            let rect = h.get_by_label(&label).rect();
            assert!(
                picture.expand(0.5).contains_rect(rect),
                "{name}: {label} at {rect:?}"
            );
            assert!(rect.width() > 4.0 && rect.height() > 4.0, "{name}: {label}");
            assert!(!lit(&h, &label), "{name}: {label}");
        }
        assert_eq!(*h.state(), None, "{name}");
    }
}

#[test]
fn the_dimension_under_the_pointer_is_reported_and_highlighted() {
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let mut h = shown(Ok(d.clone()), None);
        for dim in &d.dims {
            let label = widget::node_name(dim, Units::Mm);
            let at = h.get_by_label(&label).rect().center();
            h.hover_at(at);
            h.run();
            assert_eq!(*h.state(), Some(dim.field), "{name}: {label}");
            assert!(lit(&h, &label), "{name}: {label}");
            // And only it.
            let others = d.dims.iter().filter(|o| o.field != dim.field);
            for o in others {
                let other = widget::node_name(o, Units::Mm);
                assert!(!lit(&h, &other), "{name}: {other} while over {label}");
            }
        }
    }
}

#[test]
fn the_mark_in_the_picture_counts_as_its_dimension() {
    let d = drawing(&tool(Cutter::Flat { d: 6.0 })).unwrap();
    let mut h = shown(Ok(d.clone()), None);
    let picture = h.get_by_label(widget::PICTURE).rect();
    let f = Frame::fit(&d, picture).unwrap();
    // The shank's diameter is marked across the shank, at the middle of its length.
    let on_shank = f.at([0.0, 25.0]);
    h.hover_at(on_shank);
    h.run();
    assert_eq!(*h.state(), Some("/tool/shank_d"));
    assert!(lit(&h, "Dimension: Shank diameter 6 mm"));
    // Beside every mark and text: nothing.
    h.hover_at(picture.left_top() + egui::vec2(6.0, 6.0));
    h.run();
    assert_eq!(*h.state(), None);
}

#[test]
fn the_dimension_of_the_lit_field_is_highlighted() {
    let d = drawing(&tool(Cutter::Bull { d: 6.0, r: 1.0 })).unwrap();
    let h = shown(Ok(d), Some("/tool/cutter/r"));
    assert!(lit(&h, "Dimension: Corner radius 1 mm"));
    assert!(!lit(&h, "Dimension: Cutter diameter 6 mm"));
    // It is not the pointer's.
    assert_eq!(*h.state(), None);
}

#[test]
fn a_refused_drawing_says_why_in_its_place() {
    let mut t = tool(Cutter::Flat { d: 6.0 });
    t.flute_length = f64::NAN;
    let h = shown(drawing(&t), None);
    h.get_by_label("No drawing: Flute length must be a finite number above 0, is NaN");
    assert!(h.query_by_label(widget::PICTURE).is_none());
    assert!(h.query_by_label_contains("Dimension:").is_none());
}

#[test]
fn the_notes_stand_under_the_picture() {
    let mut t = tool(Cutter::Flat { d: 6.0 });
    t.stickout = 12.0;
    t.holder.clear();
    let h = shown(drawing(&t), None);
    let note =
        h.get_by_label("The stickout is shorter than the flute length: the shank is not drawn");
    assert!(note.rect().top() >= h.get_by_label(widget::PICTURE).rect().bottom());
}

#[test]
fn a_cutter_thinner_than_a_line_is_said_to_be() {
    let mut t = tool(Cutter::Flat { d: 0.01 });
    t.stickout = 5000.0;
    t.holder.clear();
    let h = shown(drawing(&t), None);
    h.get_by_label_contains("To scale, the cutter is thinner than a line on the screen");
    // An ordinary tool is not.
    let h = shown(drawing(&tool(Cutter::Flat { d: 6.0 })), None);
    assert!(h.query_by_label_contains("thinner than a line").is_none());
}

#[test]
fn no_room_and_huge_values_draw_nothing_wrong() {
    // A window too small for the picture's margins.
    let d = drawing(&tool(Cutter::Ball { d: 6.0 })).unwrap();
    let h = shown_at(Ok(d), None, [90.0, 60.0]);
    assert!(h.query_by_label_contains("Dimension:").is_none());
    // Values at the edge of what a number holds.
    for x in [1e300, 1e-300, f64::MAX, f64::MIN_POSITIVE] {
        let mut t = tool(Cutter::Flat { d: 6.0 });
        t.stickout = x.max(t.flute_length);
        t.holder.clear();
        shown(drawing(&t), Some("/tool/stickout"));
        let mut t = tool(Cutter::Vbit {
            d: x,
            angle: 90.0,
            tip_d: 0.0,
        });
        t.holder.clear();
        shown(drawing(&t), Some("/tool/cutter/angle"));
    }
}
