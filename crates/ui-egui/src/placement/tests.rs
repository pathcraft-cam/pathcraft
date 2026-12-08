//! M2b.16: the placement presets and the notices (UX-9, D59).

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::messages::Scope;
use crate::view3d::camera::StandardView;
use pathcraft_engine::Severity;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &str = include_str!("../../../../corpus/07-pocket-rect/job.json");
const BLOCK_STL: &[u8] = include_bytes!("../../../../corpus/01-block/part.stl");
const PART_PATH: &str = "/w/plate.dxf";
const BLOCK_PATH: &str = "/w/block.stl";

/// The identities used for an absent transform or orientation are the job format's.
#[test]
fn absent_transform_and_orientation_are_the_formats_identity() {
    assert_eq!(IDENTITY, pathcraft_job::IDENTITY);
    assert_eq!(ROT_IDENTITY, pathcraft_job::ROT_IDENTITY);
    assert_eq!(transform_of(&json!({})), Ok(pathcraft_job::IDENTITY));
    assert_eq!(
        orientation_of(&json!({"wcs": {}})),
        Ok(pathcraft_job::ROT_IDENTITY)
    );
}

fn b(min: [f64; 3], max: [f64; 3]) -> Bounds {
    Bounds { min, max }
}

fn placing(part: Bounds, stock: Bounds) -> Placing {
    Placing {
        setup: "top".into(),
        part: PartBox {
            id: "p".into(),
            bounds: part,
            drawing: false,
        },
        stock,
        origin: Some([0.0, 0.0, 15.0]),
        orientation: pathcraft_job::ROT_IDENTITY,
    }
}

fn moved(t: [[f64; 4]; 3]) -> [f64; 3] {
    [t[0][3], t[1][3], t[2][3]]
}

fn xy(x: Pos, y: Pos) -> Preset {
    Preset::Xy { x, y }
}

/// Each cell of the picker (M2c.8) moves the box as the preset it replaced did (M2b.16's
/// table, unchanged), and the new cells (the edges' middles, the half height) where they say.
#[test]
fn each_preset_shifts_the_box_where_it_says() {
    // A 60 × 40 drawing on the bottom corner of an 80 × 60 × 15 mm stock, origin on its top.
    let part = b([0.0, 0.0, -15.0], [60.0, 40.0, -15.0]);
    let stock = b([0.0, 0.0, -15.0], [80.0, 60.0, 0.0]);
    use Pos::{Max, Mid, Min};
    let cases = [
        // The presets of M2b.16 under their places on the picker.
        (Preset::CentreOnTop, [10.0, 10.0, 15.0]),
        (xy(Mid, Mid), [10.0, 10.0, 0.0]),
        (Preset::Z(Max), [0.0, 0.0, 15.0]),
        (Preset::Z(Min), [0.0, 0.0, 0.0]),
        (xy(Max, Max), [20.0, 20.0, 0.0]),
        (xy(Min, Max), [0.0, 20.0, 0.0]),
        (xy(Max, Min), [20.0, 0.0, 0.0]),
        (xy(Min, Min), [0.0, 0.0, 0.0]),
        // The picker's new places.
        (xy(Mid, Max), [10.0, 20.0, 0.0]),
        (xy(Mid, Min), [10.0, 0.0, 0.0]),
        (xy(Min, Mid), [0.0, 10.0, 0.0]),
        (xy(Max, Mid), [20.0, 10.0, 0.0]),
        (Preset::Z(Mid), [0.0, 0.0, 7.5]),
    ];
    for (p, d) in cases {
        assert_eq!(shift(p, &part, &stock), Some(d), "{p:?}");
    }
    assert_eq!(cases.len() + 1, Preset::all().count());
    assert_eq!(shift(Preset::Origin, &part, &stock), None);
    // The old presets' labels name the same places.
    for (label, p) in [
        (CENTRE, xy(Mid, Mid)),
        (TOP, Preset::Z(Max)),
        (BOTTOM, Preset::Z(Min)),
        (FRONT_LEFT, xy(Min, Min)),
        (FRONT_RIGHT, xy(Max, Min)),
        (BACK_LEFT, xy(Min, Max)),
        (BACK_RIGHT, xy(Max, Max)),
    ] {
        assert_eq!(p.label(), label);
    }
    // Every preset is named once, and listed as one `job.edit`.
    let mut labels: Vec<&str> = Preset::all().map(|p| p.label()).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), 14);
    for p in Preset::all() {
        assert!(
            crate::actions::action(p.label()).is_some_and(|a| a.commands == ["job.edit"]),
            "{p:?}"
        );
    }
    // The grid is drawn seen from above, the back row first; the levels top first.
    assert_eq!(
        Preset::GRID.map(|p| p.name()),
        [
            "back left corner",
            "middle of the back",
            "back right corner",
            "middle of the left side",
            "centre",
            "middle of the right side",
            "front left corner",
            "middle of the front",
            "front right corner",
        ]
    );
    assert_eq!(
        Preset::LEVELS,
        [Preset::Z(Max), Preset::Z(Mid), Preset::Z(Min)]
    );
    assert_eq!(
        xy(Min, Mid).what(false, "G54"),
        "Against the stock's left side (X min), its middle over the stock's middle in Y; its \
         height stays."
    );
    assert_eq!(
        Preset::Z(Mid).what(true, "G54"),
        "Its plane halfway up the stock (along Z of the workpiece frame); X and Y stay."
    );
}

/// A preset is "where the part sits" when it would not move it beyond the slack, each axis
/// judged alone; the origin is no place on the stock.
#[test]
fn a_part_sits_at_a_preset_when_it_would_not_move() {
    use Pos::{Max, Mid, Min};
    let stock = b([0.0, 0.0, -15.0], [80.0, 60.0, 0.0]);
    let part = b([10.0, 0.0, -15.0], [70.0, 40.0, -15.0]);
    let at: Vec<Preset> = Preset::all().filter(|p| sits(*p, &part, &stock)).collect();
    assert_eq!(at, [xy(Mid, Min), Preset::Z(Min)]);
    // Within the slack it still sits; past it, not.
    let near = b([10.0005, 0.0, -15.0], [70.0005, 40.0, -15.0]);
    assert!(sits(xy(Mid, Min), &near, &stock));
    let off = b([10.002, 0.0, -15.0], [70.002, 40.0, -15.0]);
    assert!(!sits(xy(Mid, Min), &off, &stock));
    // A part as wide and as tall as its stock sits at every place along those axes.
    let full = b([0.0, 20.0, -15.0], [80.0, 60.0, 0.0]);
    let at: Vec<Preset> = Preset::all().filter(|p| sits(*p, &full, &stock)).collect();
    assert_eq!(
        at,
        [
            xy(Min, Max),
            xy(Mid, Max),
            xy(Max, Max),
            Preset::Z(Max),
            Preset::Z(Mid),
            Preset::Z(Min),
        ]
    );
    assert!(!sits(Preset::Origin, &part, &stock));
}

/// The move goes back to the job frame through the setup's orientation (rule 7), keeps the
/// part's own rotation, and changes only what moves.
#[test]
fn a_move_goes_back_through_the_orientation_and_keeps_the_rotation() {
    let part = b([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    let stock = b([0.0, 0.0, 0.0], [30.0, 10.0, 10.0]);
    // A part turned 90° about Z, moved by (1, 2, 3.00001).
    let t = [
        [0.0, -1.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 2.0],
        [0.0, 0.0, 1.0, 3.00001],
    ];
    let mut p = placing(part, stock);
    // Centring moves it by 10 along the workpiece X only: Z keeps its odd value.
    let n = placed(t, xy(Pos::Mid, Pos::Mid), &p).unwrap();
    assert_eq!(n[0], [0.0, -1.0, 0.0, 11.0]);
    assert_eq!(n[1], t[1]);
    assert_eq!(n[2], t[2]);
    // The workpiece frame turned 90° about Z (its X is the job's Y): the same move is along
    // the job's Y.
    p.orientation = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let n = placed(t, xy(Pos::Mid, Pos::Mid), &p).unwrap();
    assert_eq!(moved(n), [1.0, 12.0, 3.00001]);
    // The part's zero on the origin: the origin's place in the job frame.
    assert_eq!(
        moved(placed(t, Preset::Origin, &p).unwrap()),
        [0.0, 0.0, 15.0]
    );
    p.origin = None;
    assert!(placed(t, Preset::Origin, &p).is_err());
    // A moved coordinate is rounded to 0.0001 mm (the scene's points are f32).
    let p = placing(b([0.0; 3], [1.0; 3]), b([0.0; 3], [1.0, 1.0, 1.0000000004]));
    assert_eq!(
        moved(placed(t, Preset::Z(Pos::Max), &p).unwrap()),
        [1.0, 2.0, 3.0]
    );
    // Non-finite numbers are refused.
    let p = placing(
        b([-f64::MAX, 0.0, 0.0], [1.0; 3]),
        b([0.0; 3], [f64::MAX, 1.0, 1.0]),
    );
    assert!(placed(t, xy(Pos::Mid, Pos::Mid), &p).is_err());
}

#[test]
fn notices_say_where_and_by_how_much() {
    let stock = b([0.0, 0.0, -15.0], [80.0, 60.0, 0.0]);
    let part = |min, max| PartBox {
        id: "plate".into(),
        bounds: b(min, max),
        drawing: true,
    };
    // Inside, and on its faces within the slack: nothing.
    assert_eq!(
        part_outside(
            "top",
            0,
            &part([0.0, 0.0, -15.0], [80.0, 60.0, 0.0005]),
            &stock
        ),
        None
    );
    let n = part_outside(
        "top",
        2,
        &part([50.0, 10.0, 0.0], [110.0, 50.0, 0.0]),
        &stock,
    )
    .unwrap();
    assert_eq!(n.code, code::PART_OUTSIDE_STOCK);
    assert_eq!(
        n.text,
        "Part plate sticks out of the stock of setup top: 30 mm past its right side (X max)"
    );
    assert_eq!(n.pointer, "/parts/2/transform");
    let n = part_outside(
        "top",
        0,
        &part([100.0, -20.5, 3.0], [160.0, 19.5, 3.0]),
        &stock,
    )
    .unwrap();
    assert!(
        n.text
            .starts_with("Part plate lies outside the stock of setup top (")
            && n.text.contains("80 mm past its right side (X max)")
            && n.text.contains("20.5 mm past its front (Y min)")
            && n.text.contains("3 mm past its top (Z max)"),
        "{}",
        n.text
    );

    // The machine's travel: a rotary axis or a missing travel gives no axes.
    let grbl = serde_json::json!({ "axes": [
        { "name": "X", "kind": "linear", "dir": [2, 0, 0], "min": 0, "max": 300 },
        { "name": "Y", "kind": "linear", "dir": [0, 1, 0], "min": 0, "max": 300 },
        { "name": "Z", "kind": "linear", "dir": [0, 0, 1], "min": -80, "max": 0 },
    ]});
    let axes = travels(&grbl).unwrap();
    assert_eq!(axes[0].dir, [1.0, 0.0, 0.0]);
    let mut rotary = grbl.clone();
    rotary["axes"][2] = serde_json::json!({ "name": "A", "kind": "rotary", "dir": [1, 0, 0] });
    assert_eq!(travels(&rotary), None);
    let mut bare = grbl.clone();
    bare["axes"][0] = serde_json::json!({ "name": "X", "kind": "linear" });
    assert_eq!(travels(&bare), None);
    assert_eq!(stock_over_travel(("top", 0), &stock, "m", &axes), None);
    let big = b([0.0, 0.0, -90.0], [804.0, 300.0005, 0.0]);
    let n = stock_over_travel(("top", 1), &big, "generic-grbl-300x300", &axes).unwrap();
    assert_eq!(
        n.text,
        "The stock of setup top (804 × 300 × 90 mm) is larger than machine \
         generic-grbl-300x300 can travel: 804 mm along X, which travels 300 mm; 90 mm along \
         Z, which travels 80 mm"
    );
    assert_eq!(n.pointer, "/setups/1/stock/shape");

    let setup = serde_json::json!({ "operations": [
        { "geometry": { "part": "plate" } }, { "geometry": { "part": "plate" } }
    ], "verify_part": "solid", "stock": { "shape": { "box": {} } } });
    assert_eq!(
        used_parts(&setup),
        Some(vec!["plate".into(), "solid".into()])
    );
    assert_eq!(used_parts(&serde_json::json!({ "operations": [] })), None);
}

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.into(), POCKET_DXF.to_vec());
    host.files.insert(BLOCK_PATH.into(), BLOCK_STL.to_vec());
    host
}

/// Places the new setup's stock with the part on its left, front and bottom sides (M2c.3): for
/// a part whose box starts at the job frame's zero, the box from there to the sizes.
fn at_part_corner(s: &mut Script<'_, '_>) {
    s.choose("Part in stock X", "Left side");
    s.choose("Part in stock Y", "Front side");
    s.choose("Part in stock Z", "Bottom face");
}

/// A new job with the part at `path` imported where its file puts it, and setup `top`: a box
/// stock of size `max` with the part on its left, front and bottom sides, the origin on its
/// top front left corner. The part is selected, and the Geometry tab, whose *Place* group
/// places it (M2g.14), is open.
fn job_with(path: &str, max: [u32; 3]) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", path);
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "top", max);
    at_part_corner(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    assert_eq!(s.shell().selected_setup(), Some("top"));
    select_part(&mut s);
    s.click("Geometry");
    h
}

fn select_part(s: &mut Script<'_, '_>) {
    let id = s.shell().job().unwrap()["parts"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    s.click(&format!("Part {id}"));
}

fn transform(shell: &Shell) -> [[f64; 4]; 3] {
    transform_of(&shell.job().unwrap()["parts"][0]).unwrap()
}

fn ran(s: &Script<'_, '_>) -> Vec<String> {
    let step = s.steps.last().map(|st| st.log.clone()).unwrap_or_default();
    s.shell().log()[step].iter().map(|r| r.id.clone()).collect()
}

fn undo_steps(shell: &Shell) -> usize {
    shell.ws.job.as_ref().map_or(0, |j| j.undo.len())
}

/// The review's case (W2): the DXF of corpus 07 lands on the stock's bottom corner; one click
/// puts it where the corpus job has it, (10, 10, 15). Every preset is one `job.edit`, one
/// undo step, and an undo puts the part back.
#[test]
fn presets_place_a_drawing_each_in_one_undo_step() {
    let mut h = job_with(PART_PATH, [80, 60, 15]);
    let mut s = Script::new(&mut h);
    assert_eq!(moved(transform(s.shell())), [0.0, 0.0, 0.0]);
    // A drawing's flatness is said in the buttons' tooltips, not beside them (the ribbon
    // holds no notes, M2d.3).
    assert!(s.h.query_by_label_contains("A drawing is flat").is_none());
    let about = description(s.h, CENTRE_ON_TOP);
    assert!(about.contains("A drawing is flat"), "{about}");
    let cases = [
        (CENTRE_ON_TOP, [10.0, 10.0, 15.0]),
        (BOTTOM, [10.0, 10.0, 0.0]),
        (BACK_RIGHT, [20.0, 20.0, 0.0]),
        (FRONT_LEFT, [0.0, 0.0, 0.0]),
        (CENTRE, [10.0, 10.0, 0.0]),
        (TOP, [10.0, 10.0, 15.0]),
        (BACK_LEFT, [0.0, 20.0, 15.0]),
        (FRONT_RIGHT, [20.0, 0.0, 15.0]),
        // The picker's new places (M2c.8).
        (BACK, [10.0, 20.0, 15.0]),
        (LEFT, [0.0, 10.0, 15.0]),
        (RIGHT, [20.0, 10.0, 15.0]),
        (FRONT, [10.0, 0.0, 15.0]),
        (MIDDLE, [10.0, 0.0, 7.5]),
        (ORIGIN, [0.0, 0.0, 15.0]),
    ];
    for (label, at) in cases {
        let before = (transform(s.shell()), undo_steps(s.shell()));
        s.click(label);
        assert_eq!(ran(&s), ["job.edit", "job.get", "view.scene"], "{label}");
        assert_eq!(moved(transform(s.shell())), at, "{label}");
        assert_eq!(undo_steps(s.shell()), before.1 + 1, "{label}");
        assert!(
            s.shell().ws.job.as_ref().unwrap().undo[0]
                .starts_with("place part plate on the stock: "),
            "{label}"
        );
        // One undo step: an undo puts it back; a redo places it again.
        s.click("Job");
        s.click("Undo");
        assert_eq!(transform(s.shell()), before.0, "{label}");
        s.click("Redo");
        assert_eq!(moved(transform(s.shell())), at, "{label}");
        select_part(&mut s);
        s.click("Geometry");
    }
    // Already there: nothing is sent, and the Messages tab says so.
    s.click(ORIGIN);
    assert!(ran(&s).is_empty());
    assert!(
        s.shell()
            .msgs
            .current()
            .iter()
            .any(|m| m.code == code::NOTHING_CHANGED && m.text.contains("already there"))
    );
    // On the stock top, centred: the corpus job's transform exactly.
    s.click(CENTRE_ON_TOP);
    let corpus: Value = serde_json::from_str(POCKET_JOB).unwrap();
    assert_eq!(
        transform(s.shell()),
        transform_of(&corpus["parts"][0]).unwrap()
    );
    // The scene agrees: the drawing's plane on the stock top, centred.
    let ViewState::Ready(l) = s.shell().view.state() else {
        panic!("no scene")
    };
    assert_eq!(l.parts[0].bounds, b([10.0, 10.0, 0.0], [70.0, 50.0, 0.0]));
}

/// The accessibility description of the button labelled `label`: what its tooltip says.
fn description(h: &Harness<'_, Shell>, label: &str) -> String {
    h.get_by_label(label)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

/// The labels of the picker's cells shown selected (toggled on).
fn selected(h: &Harness<'_, Shell>) -> Vec<&'static str> {
    Preset::GRID
        .into_iter()
        .chain(Preset::LEVELS)
        .map(Preset::label)
        .filter(|l| {
            h.get_by_label(l).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
        })
        .collect()
}

/// The picker (M2c.8) shows where the part sits: a place in X and Y and a level in Z, each on
/// its own, following the part as a cell, a button or the part's editor moves it; none while
/// the presets cannot run.
#[test]
fn the_picker_shows_where_the_part_sits() {
    let mut h = job_with(PART_PATH, [80, 60, 15]);
    // Where its file puts it: the stock's bottom front left corner.
    assert_eq!(selected(&h), [FRONT_LEFT, BOTTOM]);
    let mut s = Script::new(&mut h);
    s.click(BACK);
    assert_eq!(selected(s.h), [BACK, BOTTOM]);
    s.click(MIDDLE);
    assert_eq!(selected(s.h), [BACK, MIDDLE]);
    s.click(CENTRE_ON_TOP);
    assert_eq!(selected(s.h), [CENTRE, TOP]);
    // Moved off every place in X by its editor: only its level stays selected.
    s.type_into("Position (mm) x", "13");
    assert!(
        s.h.get_by_label(CENTRE).accesskit_node().is_disabled(),
        "the cells wait for the editor's values"
    );
    assert!(selected(s.h).is_empty());
    s.click("Apply part");
    assert_eq!(selected(s.h), [TOP]);
    s.click(RIGHT);
    assert_eq!(selected(s.h), [RIGHT, TOP]);
    // Each cell is a button whose tooltip says in words where it puts the part.
    for p in Preset::GRID.into_iter().chain(Preset::LEVELS) {
        let n = s.h.get_by_label(p.label());
        assert_eq!(n.accesskit_node().role(), egui::accesskit::Role::Button);
    }
    s.h.get_by_label(FRONT).hover();
    s.h.run();
    s.h.get_by_label_contains("Against the stock's front (Y min)");
}

/// A mesh part turned 90° about Z: the presets move it by its box in the setup's frame and
/// keep its rotation.
#[test]
fn presets_place_a_rotated_mesh_part() {
    let mut h = job_with(BLOCK_PATH, [120, 120, 30]);
    let mut s = Script::new(&mut h);
    s.click("Advanced part fields");
    for (cell, v) in [
        ("1 column 1", "0"),
        ("1 column 2", "-1"),
        ("2 column 1", "1"),
        ("2 column 2", "0"),
    ] {
        s.type_into(&format!("Rotate, scale, mirror row {cell}"), v);
    }
    // While the editor holds values not applied, the presets wait.
    assert!(
        s.h.get_by_label(CENTRE_ON_TOP)
            .accesskit_node()
            .is_disabled()
    );
    s.click("Apply part");
    assert!(
        !s.h.get_by_label(CENTRE_ON_TOP)
            .accesskit_node()
            .is_disabled()
    );
    let ViewState::Ready(l) = s.shell().view.state() else {
        panic!("no scene")
    };
    // The 100 × 60 × 20 mm block, turned: 60 along X, 100 along Y.
    let before = l.parts[0].bounds;
    assert_eq!(
        (before.max[0] - before.min[0], before.max[1] - before.min[1]),
        (60.0, 100.0)
    );
    s.click(CENTRE_ON_TOP);
    assert_eq!(ran(&s), ["job.edit", "job.get", "view.scene"]);
    let t = transform(s.shell());
    assert_eq!(
        [t[0][0], t[0][1], t[1][0], t[1][1]],
        [0.0, -1.0, 1.0, 0.0],
        "{t:?}"
    );
    let ViewState::Ready(l) = s.shell().view.state() else {
        panic!("no scene")
    };
    assert_eq!(
        l.parts[0].bounds,
        b([30.0, 10.0, -20.0], [90.0, 110.0, 0.0])
    );
    s.click(BOTTOM);
    let ViewState::Ready(l) = s.shell().view.state() else {
        panic!("no scene")
    };
    assert_eq!(
        l.parts[0].bounds,
        b([30.0, 10.0, -30.0], [90.0, 110.0, -10.0])
    );
}

/// With two setups the presets use the selected one's stock; without a setup, or with a stock
/// made from the part, they say why they cannot.
#[test]
fn presets_act_for_the_selected_setup_and_say_why_not() {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", PART_PATH);
    // No setup yet: the Place group is disabled and says why.
    assert!(s.h.get_by_label(CENTRE).accesskit_node().is_disabled());
    let why = s.shell().place_target().err().unwrap_or_default();
    assert!(
        why.starts_with("Choose the stock and origin first"),
        "{why}"
    );
    s.click("Job");
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "top", [80, 60, 15]);
    at_part_corner(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "big", [200, 100, 10]);
    at_part_corner(&mut s);
    s.click("Add the setup");
    assert_eq!(s.shell().selected_setup(), Some("big"));
    select_part(&mut s);
    s.click("Geometry");
    let setup = |s: &Script<'_, '_>| s.shell().place_target().map(|(_, _, p)| p.setup);
    assert_eq!(setup(&s).as_deref(), Ok("big"));
    let about = description(s.h, ORIGIN);
    assert!(about.contains("On the stock of setup big"), "{about}");
    assert!(about.contains("the part moves for every setup"), "{about}");
    s.click(CENTRE);
    assert_eq!(moved(transform(s.shell())), [70.0, 30.0, 0.0]);
    // The setup's node in the job tree makes it the active setup (M2b.17).
    s.click("Setup top");
    assert_eq!(s.shell().selected_setup(), Some("top"));
    select_part(&mut s);
    assert_eq!(s.shell().selected_setup(), Some("top"));
    assert_eq!(setup(&s).as_deref(), Ok("top"));
    s.click(CENTRE);
    assert_eq!(moved(transform(s.shell())), [10.0, 10.0, 0.0]);
}

fn notices(shell: &Shell) -> Vec<(String, String)> {
    shell
        .msgs
        .current()
        .iter()
        .filter(|m| m.scope == Scope::Notice)
        .inspect(|m| assert_eq!(m.severity, Severity::Warning))
        .map(|m| (m.code.clone(), m.text.clone()))
        .collect()
}

/// A part outside its stock and a stock larger than the machine's travel are notices (D59):
/// warnings in the Messages tab with a place to show, outlines in the 3D view; the job stays
/// valid; they go when the condition does.
#[test]
fn notices_come_and_go_with_their_condition() {
    let mut h = job_with(PART_PATH, [80, 60, 15]);
    let mut s = Script::new(&mut h);
    assert!(notices(s.shell()).is_empty());
    assert!(s.shell().view.notices().is_empty());
    s.type_into("Position (mm) x", "50");
    s.click("Apply part");
    assert_eq!(
        ran(&s),
        ["job.validate", "job.edit", "job.get", "view.scene"]
    );
    assert_eq!(
        notices(s.shell()),
        [(
            code::PART_OUTSIDE_STOCK.to_owned(),
            "Part plate sticks out of the stock: 30 mm past its right side (X max)".to_owned()
        )]
    );
    // No toast for a notice; the badge counts it; the view outlines the part's box.
    assert!(s.shell().msgs.toast().is_none());
    assert_eq!(s.shell().msgs.counts().warnings, 1);
    assert_eq!(s.shell().view.notices().len(), 1);
    assert_eq!(
        s.shell()
            .view
            .notice_edges(&s.shell().view.notices()[0])
            .len(),
        12
    );
    // The job is valid as it is.
    let job = s.shell().job().unwrap().clone();
    assert!(pathcraft_job::Job::from_json(&job.to_string(), &crate::harness::library()).is_ok());
    // Another action keeps it while it stands, and once more nothing is added: the view
    // loaded again, as after any change of the job.
    s.h.state_mut().refresh_view();
    s.h.run();
    assert_eq!(notices(s.shell()).len(), 1);
    let earlier = s.shell().msgs.earlier().len();
    // Its button shows the part's move.
    s.click("Messages");
    s.click(crate::messages::SHOW_FIELD);
    assert!(matches!(s.shell().selection(), crate::Selection::Part(p) if p == "plate"));
    // Placed on the stock, it goes (to Earlier).
    s.click(CENTRE_ON_TOP);
    assert!(notices(s.shell()).is_empty());
    assert!(s.shell().view.notices().is_empty());
    assert_eq!(s.shell().msgs.earlier().len(), earlier + 1);

    // The stock larger than the 300 × 300 × 80 mm machine.
    s.click("Properties of top");
    s.type_into("Stock size (mm) x", "400");
    s.type_into("Stock size (mm) z", "90");
    s.click(crate::editors::APPLY_PROPERTIES);
    assert_eq!(
        notices(s.shell()),
        [(
            code::STOCK_OVER_TRAVEL.to_owned(),
            "The stock (400 × 60 × 90 mm) is larger than machine \
             generic-grbl-300x300 can travel: 400 mm along X, which travels 300 mm; 90 mm \
             along Z, which travels 80 mm"
                .to_owned()
        )]
    );
    s.type_into("Stock size (mm) x", "80");
    s.type_into("Stock size (mm) z", "15");
    s.click(crate::editors::APPLY_PROPERTIES);
    assert!(notices(s.shell()).is_empty());
    // An undo brings the condition, and the notice, back.
    s.click("Job");
    s.click("Undo");
    assert_eq!(notices(s.shell()).len(), 1);
    let notice = notices(s.shell()).remove(0);
    // Without its setup there is no stock to judge by: the notice goes with it. A quiet setup
    // has no row and so no bin (M2f.2), so the setup goes as one of two does.
    s.click("Add setup");
    crate::harness::fill_new_setup(&mut s, "second", [10, 10, 10]);
    s.click("Add the setup");
    s.click("Setup top");
    s.click("Remove setup top");
    assert_eq!(
        s.shell().job().unwrap()["setups"].as_array().map(Vec::len),
        Some(1)
    );
    assert!(!notices(s.shell()).contains(&notice));
}

/// The triad in the canvas's corner shows the frame's axes however the view is turned (V5),
/// in the job frame too.
#[test]
fn the_corner_triad_follows_the_view() {
    let mut h = harness_sized(shell_with(host()), TALL);
    let mut s = Script::new(&mut h);
    s.click("New job");
    assert_eq!(s.shell().view.corner_triad(), None);
    s.click("Geometry");
    s.pick_file("Import part…", PART_PATH);
    let canvas = s.shell().view.canvas().unwrap();
    s.h.state_mut()
        .view
        .camera_mut()
        .set_view(StandardView::Top);
    s.h.run();
    let (c, [x, y, z]) = s.shell().view.corner_triad().unwrap();
    // The view cube's centre (M2g.11), its arrows from there.
    let corner = crate::view3d::triad_rect(canvas);
    assert!(canvas.contains(c) && (c - corner.center()).length() < 0.5);
    let (x, y) = (x.unwrap() - c, y.unwrap() - c);
    assert!(x.x > 20.0 && x.y.abs() < 0.5, "{x:?}");
    assert!(y.y < -20.0 && y.x.abs() < 0.5, "{y:?}");
    assert_eq!(z, None);
    s.h.state_mut()
        .view
        .camera_mut()
        .set_view(StandardView::Front);
    s.h.run();
    let (c, [x, y, z]) = s.shell().view.corner_triad().unwrap();
    assert!((x.unwrap() - c).x > 20.0);
    assert_eq!(y, None);
    assert!((z.unwrap() - c).y < -20.0);
}
