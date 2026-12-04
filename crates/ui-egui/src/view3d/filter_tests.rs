//! M2c.12 without a window: the kinds and their sets, the filter narrowed to what an operation
//! can use and restored, and the view's picks within the filter.

use super::Choosing;
use super::View3d;
use super::filter::PickKind;
use super::filter::PickKinds;
use super::filter::SelectionFilter;
use super::filter::usable_by;
use super::pick::PickScene;
use super::pick::Picked;
use super::pick_tests::scene;
use super::pick_tests::top_camera;

const PART: PickKind = PickKind::Part;
const CONTOUR: PickKind = PickKind::Contour;
const SEGMENT: PickKind = PickKind::Segment;

#[test]
fn kinds_are_a_set_of_variants_named_for_the_popover() {
    let all = PickKinds::all();
    assert_eq!(all, PickKinds::default());
    assert_eq!(all.iter().collect::<Vec<_>>(), PickKind::ALL);
    assert_eq!(all.words(), "parts, drawing contours and toolpath segments");
    let two = all.with(CONTOUR, false);
    assert!(two.contains(PART) && !two.contains(CONTOUR) && two.contains(SEGMENT));
    assert_eq!(two.words(), "parts and toolpath segments");
    assert_eq!(PickKinds::NONE.words(), "nothing");
    assert!(PickKinds::NONE.is_empty());
    assert_eq!(two.and(PickKinds::of(&[CONTOUR])), PickKinds::NONE);
    assert_eq!(two.with(CONTOUR, true), all);
    // Every kind has its own name, and a pick its kind.
    let names: std::collections::BTreeSet<&str> = PickKind::ALL.map(PickKind::name).into();
    assert_eq!(names.len(), PickKind::ALL.len());
    assert_eq!(PART.name(), "Pick parts");
    assert_eq!(
        PickKind::of(&Picked::Contour {
            part: "p".into(),
            curve: 0
        }),
        CONTOUR
    );
    assert!(!two.allows(&Picked::Contour {
        part: "p".into(),
        curve: 0
    }));
}

/// Contours for profile, pocket and drill (a drill's circles are contours of the scene); a part
/// for facing and the operations on a whole part.
#[test]
fn what_each_operation_kind_can_use() {
    let contours = PickKinds::of(&[CONTOUR]);
    for kind in ["profile", "pocket", "adaptive", "chamfer", "drill"] {
        assert_eq!(usable_by(kind), contours, "{kind}");
    }
    let part = PickKinds::of(&[PART]);
    for kind in ["facing", "zlevel", "dropcutter", "waterline", ""] {
        assert_eq!(usable_by(kind), part, "{kind}");
    }
}

#[test]
fn the_filter_narrows_to_what_the_operation_can_use_and_comes_back() {
    let contours = PickKinds::of(&[CONTOUR]);
    let mut f = SelectionFilter::default();
    assert!(!f.is_filtering());
    assert!(f.describe().contains("everything"), "{}", f.describe());
    assert!(f.set(SEGMENT, false));
    assert!(f.is_filtering());
    assert_eq!(
        f.describe(),
        "Selection filter on: a click picks only parts and drawing contours"
    );
    let before = f;
    // Choosing: only contours, the others off and refused.
    f.narrow(contours);
    assert!(f.is_narrowed());
    assert_eq!((f.kinds(), f.usable()), (contours, contours));
    assert!(!f.is_filtering(), "every kind it can use is on");
    assert!(!f.set(PART, true), "a kind it cannot use stays off");
    assert!(!f.set(SEGMENT, true));
    assert_eq!(f.kinds(), contours);
    // The user chooses freely among the usable ones.
    assert!(f.set(CONTOUR, false));
    assert!(f.is_filtering());
    assert!(f.kinds().is_empty());
    assert!(f.set(CONTOUR, true));
    // Another operation's choosing takes over: from the filter of before again.
    f.narrow(PickKinds::of(&[PART]));
    assert_eq!(f.kinds(), PickKinds::of(&[PART]));
    f.restore();
    assert_eq!(f, before);
    // Restoring twice changes nothing.
    f.restore();
    assert_eq!(f, before);
}

#[test]
fn a_filter_without_any_usable_kind_switches_them_on() {
    let mut f = SelectionFilter::default();
    assert!(f.set(CONTOUR, false));
    f.narrow(PickKinds::of(&[CONTOUR]));
    assert_eq!(
        f.kinds(),
        PickKinds::of(&[CONTOUR]),
        "a click always does something"
    );
    f.restore();
    assert_eq!(f.kinds(), PickKinds::all().with(CONTOUR, false));
}

/// What `v` picks at `p` (a 1:1 view, the pick tests' radius).
fn at(v: &mut View3d, p: [f64; 3]) -> Option<Picked> {
    let [x, y, _] = v.camera.project(p, 1.0);
    v.pick([x, y], 0.5)
}

fn view() -> View3d {
    let mut v = View3d::new();
    v.set_pick_scene(PickScene::new(scene()));
    v.camera = top_camera();
    v.aspect = 1.0;
    v
}

/// Each kind on and off, on the pick tests' scene: the cube, its top square (curve 0) and a
/// line beside it (curve 1), and a toolpath with a cut beside the cube. The M2b.6 rules apply
/// among the kinds let through.
#[test]
fn each_kind_is_picked_only_while_it_is_on() {
    let mut v = view();
    let cube = Some(Picked::Part { id: "cube".into() });
    let curve = |curve| {
        Some(Picked::Contour {
            part: "outline".into(),
            curve,
        })
    };
    let (inside, edge, line, cut) = (
        [3.0, 7.0, 10.0],
        [9.8, 5.0, 10.0],
        [15.0, 5.0, 10.0],
        [24.0, 0.25, 5.0],
    );
    assert_eq!(at(&mut v, inside), cube);
    assert_eq!(at(&mut v, edge), curve(0));
    assert_eq!(at(&mut v, line), curve(1));
    assert!(matches!(at(&mut v, cut), Some(Picked::Segment(s)) if s.index == 3));

    // Parts off: the cube is not picked; the line on its surface still is.
    assert!(v.set_pick_kind(PART, false));
    assert_eq!(at(&mut v, inside), None);
    assert_eq!(at(&mut v, edge), curve(0));
    assert!(v.set_pick_kind(PART, true));

    // Contours off: the edge on the cube is the cube, the line beside it nothing.
    assert!(v.set_pick_kind(CONTOUR, false));
    assert_eq!(at(&mut v, edge), cube);
    assert_eq!(at(&mut v, line), None);
    assert!(matches!(at(&mut v, cut), Some(Picked::Segment(_))));
    assert!(v.set_pick_kind(CONTOUR, true));

    // Segments off.
    assert!(v.set_pick_kind(SEGMENT, false));
    assert_eq!(at(&mut v, cut), None);
    assert_eq!(at(&mut v, line), curve(1));
    assert!(v.set_pick_kind(SEGMENT, true));

    // Only segments: a part left out still hides the segment inside its footprint (segment 2
    // at z 5 under the cube's top), as it would with everything on.
    for k in [PART, CONTOUR] {
        assert!(v.set_pick_kind(k, false));
    }
    assert_eq!(at(&mut v, [8.0, 6.0, 5.0]), None);
    assert!(matches!(at(&mut v, cut), Some(Picked::Segment(_))));
}

fn choosing(usable: PickKinds) -> Choosing {
    Choosing {
        op: "outer".into(),
        usable,
        part: "outline".into(),
        chosen: Vec::new(),
        current: None,
    }
}

/// While contours are chosen the view narrows the filter and picks only the drawing's
/// contours while they are on; ending the choosing restores the filter from before.
#[test]
fn the_view_narrows_the_filter_while_contours_are_chosen() {
    let mut v = view();
    assert!(v.set_pick_kind(SEGMENT, false));
    let before = *v.selection_filter();
    let contours = PickKinds::of(&[CONTOUR]);
    v.set_choosing(Some(choosing(contours)));
    assert_eq!(v.selection_filter().kinds(), contours);
    let curve1 = Some(Picked::Contour {
        part: "outline".into(),
        curve: 1,
    });
    assert_eq!(at(&mut v, [15.0, 5.0, 10.0]), curve1);
    assert!(!v.set_pick_kind(PART, true));
    // Contours switched off in the mode: a click picks nothing.
    assert!(v.set_pick_kind(CONTOUR, false));
    assert_eq!(at(&mut v, [15.0, 5.0, 10.0]), None);
    // The shell sets the same choosing every frame: the user's choice stays.
    v.set_choosing(Some(choosing(contours)));
    assert!(v.selection_filter().kinds().is_empty());
    v.set_choosing(None);
    assert_eq!(*v.selection_filter(), before);
    assert_eq!(at(&mut v, [15.0, 5.0, 10.0]), curve1);
}
