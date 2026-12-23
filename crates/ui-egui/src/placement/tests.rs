//! M2b.16: the notices of a part outside its stock and a stock over the machine's travel (UX-9,
//! D59). *Align with stock*, which took the presets' place (M2h.9), is tested in `align_tests`.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::messages::Scope;
use crate::view3d::camera::StandardView;
use pathcraft_engine::Severity;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../../corpus/01-block/part.stl");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");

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

    // The machine's travel: its linear axes (a rotary axis moves none); a missing travel
    // gives no axes.
    let grbl = serde_json::json!({ "axes": [
        { "name": "X", "kind": "linear", "dir": [2, 0, 0], "min": 0, "max": 300 },
        { "name": "Y", "kind": "linear", "dir": [0, 1, 0], "min": 0, "max": 300 },
        { "name": "Z", "kind": "linear", "dir": [0, 0, 1], "min": -80, "max": 0 },
    ]});
    let axes = travels(&grbl).unwrap();
    assert_eq!(axes[0].dir, [1.0, 0.0, 0.0]);
    let mut rotary = grbl.clone();
    rotary["axes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "name": "A", "kind": "rotary", "dir": [-2, 0, 0] }));
    assert_eq!(travels(&rotary), Some(axes.clone()));
    assert_eq!(rotary_dir(&rotary, "A"), Some([-1.0, 0.0, 0.0]));
    assert_eq!(rotary_dir(&rotary, "B"), None);
    assert_eq!(rotary_dir(&grbl, "A"), None);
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

    // A setup that turns the part on A (along -X, through the workpiece frame's zero, M6.14):
    // a 100 × 30 × 30 bar on the axis sweeps 2·sqrt(15² + 15²) = 42.43 mm across it, more than
    // a Y travel of 40 mm, though its box is 30 mm wide.
    let bar = b([0.0, -15.0, -15.0], [100.0, 15.0, 15.0]);
    let small = [
        Travel {
            name: "X".into(),
            dir: [1.0, 0.0, 0.0],
            min: 0.0,
            max: 300.0,
        },
        Travel {
            name: "Y".into(),
            dir: [0.0, 1.0, 0.0],
            min: 0.0,
            max: 40.0,
        },
        Travel {
            name: "Z".into(),
            dir: [0.0, 0.0, 1.0],
            min: -80.0,
            max: 0.0,
        },
    ];
    assert_eq!(stock_over_travel(("bar", 0), &bar, "m4", &small), None);
    let a = Some(("A", [-1.0, 0.0, 0.0]));
    let n = stock_over_travel_turning_in(("bar", 0), &bar, "m4", &small, a, Units::Mm).unwrap();
    assert_eq!(
        n.text,
        "The stock of setup bar (100 × 30 × 30 mm), turning on A, sweeps more than machine m4 \
         can travel: 42.43 mm along Y, which travels 40 mm"
    );
    assert_eq!(n.code, code::STOCK_OVER_TRAVEL);
    // Off the axis the sweep is larger still; along the axis it is the bar's length.
    let off = b([0.0, 0.0, 0.0], [100.0, 30.0, 10.0]);
    let n = stock_over_travel_turning_in(("bar", 0), &off, "m4", &small, a, Units::Mm).unwrap();
    assert!(n.text.contains("63.25 mm along Y"), "{}", n.text);
    let long = [Travel {
        name: "X".into(),
        dir: [1.0, 0.0, 0.0],
        min: 0.0,
        max: 99.0,
    }];
    let n = stock_over_travel_turning_in(("bar", 0), &bar, "m4", &long, a, Units::Mm).unwrap();
    assert!(
        n.text.ends_with("100 mm along X, which travels 99 mm"),
        "{}",
        n.text
    );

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
/// top front left corner. The part is selected, its inspector open.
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
    h
}

fn select_part(s: &mut Script<'_, '_>) {
    let id = s.shell().job().unwrap()["parts"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    s.click(&format!("Part {id}"));
}

fn ran(s: &Script<'_, '_>) -> Vec<String> {
    let step = s.steps.last().map(|st| st.log.clone()).unwrap_or_default();
    s.shell().log()[step].iter().map(|r| r.id.clone()).collect()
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
    // Aligned with the stock by its centre (M2h.9), it goes (to Earlier).
    s.click(crate::anchor::GRID[1][1]);
    s.click(crate::align::ALIGN_WITH_STOCK);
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
