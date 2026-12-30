//! M2c.12 without a window: the kinds and their sets, what each operation can use, no filter
//! outside the geometry mode, and the chips of the mode deciding what the view picks.

use super::Choosing;
use super::View3d;
use super::filter::PickKind;
use super::filter::PickKinds;
use super::filter::usable_by;
use super::pick::PickScene;
use super::pick::Picked;
use super::pick_tests::scene;
use super::pick_tests::top_camera;

const PART: PickKind = PickKind::Part;
const CONTOUR: PickKind = PickKind::Contour;
const CIRCLE: PickKind = PickKind::Circle;
const SEGMENT: PickKind = PickKind::Segment;

#[test]
fn kinds_are_a_set_of_variants_named_for_the_chips() {
    let all = PickKinds::all();
    assert_eq!(all, PickKinds::default());
    assert_eq!(all.iter().collect::<Vec<_>>(), PickKind::ALL);
    assert_eq!(all.len(), 6);
    assert_eq!(
        all.words(),
        "parts, faces, edges, circles, contours and toolpath segments"
    );
    let two = PickKinds::of(&[CONTOUR, CIRCLE]);
    assert_eq!(two.words(), "circles and contours");
    assert_eq!(two.len(), 2);
    assert_eq!(PickKinds::NONE.words(), "nothing");
    assert!(PickKinds::NONE.is_empty());
    assert_eq!(two.and(PickKinds::of(&[PART])), PickKinds::NONE);
    assert_eq!(two.with(CIRCLE, false), PickKinds::of(&[CONTOUR]));
    // Every kind has its own name and label; the chips' names are what the tests use.
    let names: std::collections::BTreeSet<&str> = PickKind::ALL.map(PickKind::name).into();
    assert_eq!(names.len(), PickKind::ALL.len());
    assert_eq!(
        (CIRCLE.name(), CONTOUR.name()),
        ("Pick circles", "Pick contours")
    );
    assert_eq!((CIRCLE.label(), CONTOUR.label()), ("Circles", "Contours"));
    // A contour alone is a contour: whether it is a circle, the drawing says.
    let c = Picked::Contour {
        part: "p".into(),
        curve: 0,
    };
    assert_eq!(PickKind::of(&c), CONTOUR);
    assert!(two.allows(&c));
    assert!(!PickKinds::of(&[CIRCLE]).allows(&c));
}

/// Contours for profile, pocket and the other 2D operations; contours or edges for chamfer;
/// circles and contours for drill;
/// a part for facing and the operations on a whole part.
#[test]
fn what_each_operation_kind_can_use() {
    let contours = PickKinds::of(&[CONTOUR]);
    for kind in ["profile", "pocket", "adaptive", "engrave", "vcarve"] {
        assert_eq!(usable_by(kind), contours, "{kind}");
    }
    // A chamfer's contours on a drawing or edges on a STEP part (M2j.17, `edges_tests`): the
    // geometry mode keeps the kind its part has.
    assert_eq!(
        usable_by("chamfer"),
        PickKinds::of(&[CONTOUR, PickKind::Edge])
    );
    assert_eq!(usable_by("drill"), PickKinds::of(&[CIRCLE, CONTOUR]));
    assert_eq!(usable_by("thread"), PickKinds::of(&[CIRCLE, CONTOUR]));
    let part = PickKinds::of(&[PART]);
    for kind in ["facing", "zlevel", ""] {
        assert_eq!(usable_by(kind), part, "{kind}");
    }
    // A waterline's and a raster's faces (M2h.11, M2m.5, `faces_tests`).
    for kind in ["waterline", "dropcutter"] {
        assert_eq!(usable_by(kind), PickKinds::of(&[PickKind::Face]), "{kind}");
    }
}

/// What `v` picks at `p` within `tol` mm (a 1:1 view).
fn at_within(v: &mut View3d, p: [f64; 3], tol: f64) -> Option<Picked> {
    let [x, y, _] = v.camera.project(p, 1.0);
    v.pick([x, y], tol)
}

/// What `v` picks at `p` (the pick tests' radius).
fn at(v: &mut View3d, p: [f64; 3]) -> Option<Picked> {
    at_within(v, p, 0.5)
}

/// The pick tests' scene: the cube, its top square (curve 0, marked a circle here: what the
/// scene says decides) and a line beside it (curve 1), and a toolpath with a cut beside the cube.
fn view() -> View3d {
    let mut s = scene();
    s.drawings[0].circles = vec![0];
    let mut v = View3d::new();
    v.set_pick_scene(PickScene::new(s));
    v.camera = top_camera();
    v.aspect = 1.0;
    v
}

fn curve(curve: usize) -> Option<Picked> {
    Some(Picked::Contour {
        part: "outline".into(),
        curve,
    })
}

const INSIDE: [f64; 3] = [3.0, 7.0, 10.0];
const EDGE: [f64; 3] = [9.8, 5.0, 10.0];
const LINE: [f64; 3] = [15.0, 5.0, 10.0];
const CUT: [f64; 3] = [24.0, 0.25, 5.0];

/// Outside the geometry mode every kind is picked, by the M2b.6 rules alone.
#[test]
fn outside_the_mode_there_is_no_filter() {
    let mut v = view();
    assert_eq!(at(&mut v, INSIDE), Some(Picked::Part { id: "cube".into() }));
    assert_eq!(at(&mut v, EDGE), curve(0));
    assert_eq!(at(&mut v, LINE), curve(1));
    assert!(matches!(at(&mut v, CUT), Some(Picked::Segment(s)) if s.index == 3));
}

fn choosing(usable: PickKinds, kinds: PickKinds) -> Choosing {
    Choosing {
        op: "holes".into(),
        usable,
        kinds,
        part: "outline".into(),
        chosen: Vec::new(),
        current: None,
        picking: crate::view3d::groups::Picking::Faces,
    }
}

/// A drill's two chips: circles off leaves the circle out (a click passes through to the line
/// beside it), contours off leaves the line out; with both on the nearest wins. Ending the
/// choosing leaves no filter behind.
#[test]
fn a_chip_switched_off_leaves_its_kind_out_of_the_pick() {
    let mut v = view();
    let drill = usable_by("drill");
    // Between the square's edge (2 mm away) and the line (3 mm away).
    let between = [12.0, 5.0, 10.0];
    v.set_choosing(Some(choosing(drill, drill)));
    assert_eq!(at_within(&mut v, between, 3.5), curve(0));
    assert_eq!(at(&mut v, EDGE), curve(0));
    assert_eq!(at(&mut v, LINE), curve(1));
    assert_eq!(at(&mut v, INSIDE), None, "no part while choosing");
    assert_eq!(at(&mut v, CUT), None, "no segment while choosing");

    v.set_choosing(Some(choosing(drill, drill.with(CIRCLE, false))));
    assert_eq!(at_within(&mut v, between, 3.5), curve(1), "passes through");
    assert_eq!(at(&mut v, EDGE), None);
    assert_eq!(at(&mut v, LINE), curve(1));

    v.set_choosing(Some(choosing(drill, drill.with(CONTOUR, false))));
    assert_eq!(at_within(&mut v, between, 3.5), curve(0));
    assert_eq!(at(&mut v, EDGE), curve(0));
    assert_eq!(at(&mut v, LINE), None);

    v.set_choosing(Some(choosing(drill, PickKinds::NONE)));
    assert_eq!(at(&mut v, EDGE), None);
    assert_eq!(at(&mut v, LINE), None);

    v.set_choosing(None);
    assert_eq!(at(&mut v, INSIDE), Some(Picked::Part { id: "cube".into() }));
    assert_eq!(at(&mut v, EDGE), curve(0));
}

/// For an operation that cannot use circles a circle is a contour: the contours chip (were
/// there one) takes it along, and nothing else decides.
#[test]
fn a_circle_is_a_contour_for_the_other_operations() {
    let mut v = view();
    let profile = usable_by("profile");
    let c = choosing(profile, profile);
    let d = v.pick_scene().unwrap().drawing("outline").unwrap().clone();
    assert_eq!(c.kind_of(&d, 0), CONTOUR);
    let drill = choosing(usable_by("drill"), usable_by("drill"));
    assert_eq!(
        (drill.kind_of(&d, 0), drill.kind_of(&d, 1)),
        (CIRCLE, CONTOUR)
    );
    v.set_choosing(Some(c));
    assert_eq!(at(&mut v, EDGE), curve(0));
    v.set_choosing(Some(choosing(profile, PickKinds::NONE)));
    assert_eq!(at(&mut v, EDGE), None);
    // A kind switched on that the operation cannot use picks nothing extra.
    v.set_choosing(Some(choosing(
        profile,
        PickKinds::of(&[CIRCLE, PART, SEGMENT]),
    )));
    assert_eq!(at(&mut v, EDGE), None);
    assert_eq!(at(&mut v, INSIDE), None);
}

/// `pickable` agrees with `pick`: another drawing's contour, a curve past the end and a kind
/// switched off are not the mode's.
#[test]
fn pickable_keeps_to_the_drawing_and_the_chips() {
    let v = view();
    let s = v.pick_scene().unwrap();
    let drill = usable_by("drill");
    let c = choosing(drill, drill.with(CIRCLE, false));
    let contour = |part: &str, curve| Picked::Contour {
        part: part.into(),
        curve,
    };
    assert!(c.pickable(s, &contour("outline", 1)));
    assert!(!c.pickable(s, &contour("outline", 0)), "circles are off");
    assert!(!c.pickable(s, &contour("outline", 2)), "past the end");
    assert!(!c.pickable(s, &contour("other", 1)));
    assert!(!c.pickable(s, &Picked::Part { id: "cube".into() }));
}
