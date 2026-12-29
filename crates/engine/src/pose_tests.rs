//! M2g.15 (D87): a part's pose expressed by its anchor. The maths with a mirrored and scaled
//! linear map; `part.pose` for every anchor of a block and of a flat drawing; `part.transform`'s
//! `place` and its pivot `anchor`; the anchor changed by `job.edit` without moving the part; and
//! the program, which never depends on it: byte-identical G-code and report for every anchor,
//! with nesting instances too, and a judged run kept across an anchor change.

use crate::Ctx;
use crate::Registry;
use crate::commands::job::example_job_with;
use crate::corpus_tests::ctx as repo_ctx;
use crate::pose;
use crate::sha256;
use crate::tests::box_stl;
use crate::tests::ctx_with;
use crate::tests::dxf_loop;
use pathcraft_geom::Vec3;
use pathcraft_job::Along;
use pathcraft_job::Anchor;
use pathcraft_job::BoxPoint;
use serde_json::Value;
use serde_json::json;

/// Every anchor: file zero and the 27 points of the box.
fn anchors() -> Vec<Anchor> {
    let mut out = vec![Anchor::FileZero];
    for x in Along::ALL {
        for y in Along::ALL {
            for z in Along::ALL {
                out.push(Anchor::Box(BoxPoint { x, y, z }));
            }
        }
    }
    out
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

/// The position is `M a + t` for the whole linear map (a mirror and a scale in it): setting it
/// moves only the move column, and a new linear map keeps the anchor where it was.
#[test]
fn the_maths_holds_for_a_mirrored_scaled_map() {
    // Mirrored in X, scaled by 2, turned a quarter about Z, then moved.
    let t = [
        [0.0, -2.0, 0.0, 5.0],
        [-2.0, 0.0, 0.0, 7.0],
        [0.0, 0.0, 2.0, -3.0],
    ];
    let a = [10.0, 20.0, 4.0];
    assert_eq!(pose::position(&t, a), [-35.0, -13.0, 5.0]);
    let moved = pose::with_position(&t, a, [1.0, 2.0, 3.0]);
    assert_eq!(pose::linear(&moved), pose::linear(&t));
    assert!(close(pose::position(&moved, a), [1.0, 2.0, 3.0]));
    let m = [[0.0, 0.0, 3.0], [0.0, -3.0, 0.0], [3.0, 0.0, 0.0]];
    let turned = pose::with_linear(&t, a, &m);
    assert_eq!(pose::linear(&turned), m);
    assert!(close(pose::position(&turned, a), pose::position(&t, a)));
    // The file zero's position is the move column.
    assert_eq!(pose::position(&t, [0.0; 3]), [5.0, 7.0, -3.0]);
}

/// The docs' block (100 × 60 × 20 from the file's zero) and a 60 × 30 DXF plate, open in the
/// session; `edit` changes the job first.
fn session(edit: impl Fn(&mut Value)) -> Ctx {
    let stl = box_stl(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 60.0, 20.0));
    let dxf = dxf_loop(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)]);
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "block", "source": { "path": "part.stl", "sha256": sha256::hex(&stl), "format": "stl" } },
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" } }
        ]);
        edit(v);
    });
    let mut ctx = ctx_with(&[
        ("j/part.stl", stl),
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec(&job).unwrap()),
    ]);
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
        .unwrap();
    ctx
}

fn pose_of(ctx: &mut Ctx, params: Value) -> Value {
    Registry::new()
        .invoke(ctx, "part.pose", params)
        .unwrap_or_else(|e| panic!("{e}"))["value"]
        .clone()
}

fn set_anchor(ctx: &mut Ctx, part: usize, anchor: &Anchor) {
    Registry::new()
        .invoke(
            ctx,
            "job.edit",
            json!({ "patch": [{ "op": "add", "path": format!("/parts/{part}/anchor"),
                                "value": anchor }] }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
}

fn transform(ctx: &mut Ctx, part: usize) -> Value {
    let v = Registry::new().invoke(ctx, "job.get", json!({})).unwrap();
    v["value"]["job"]["parts"][part]["transform"].clone()
}

fn v3(v: &Value) -> [f64; 3] {
    serde_json::from_value(v.clone()).unwrap()
}

/// `part.pose` for every anchor of the block placed by a mirrored, scaled, turned transform:
/// the anchor's point is on the block's own box, its position `M a + t`; a new anchor never
/// moves the part and is one undo step.
#[test]
fn every_anchor_of_a_placed_block() {
    let t = json!([[0, -2, 0, 5], [-2, 0, 0, 7], [0, 0, 2, -3]]);
    let tt: [[f64; 4]; 3] = serde_json::from_value(t.clone()).unwrap();
    let mut ctx = session(|v| v["parts"][0]["transform"] = t.clone());
    for anchor in anchors() {
        set_anchor(&mut ctx, 0, &anchor);
        let now: [[f64; 4]; 3] = serde_json::from_value(transform(&mut ctx, 0)).unwrap();
        assert_eq!(now, tt, "{anchor:?} moved the part");
        let p = pose_of(&mut ctx, json!({ "part": "block" }));
        let want = anchor.point([0.0; 3], [100.0, 60.0, 20.0]);
        assert_eq!(v3(&p["point"]), want, "{anchor:?}");
        assert!(
            close(v3(&p["position"]), pose::position(&tt, want)),
            "{anchor:?}"
        );
        assert_eq!(p["box"].is_null(), anchor == Anchor::FileZero, "{anchor:?}");
    }
    // The anchor round-trips through the job, and file zero is left out of it.
    let v = Registry::new()
        .invoke(&mut ctx, "job.get", json!({}))
        .unwrap();
    assert_eq!(
        v["value"]["job"]["parts"][0]["anchor"],
        json!({ "box": { "x": "max", "y": "max", "z": "max" } })
    );
    set_anchor(&mut ctx, 0, &Anchor::FileZero);
    let v = Registry::new()
        .invoke(&mut ctx, "job.get", json!({}))
        .unwrap();
    assert!(v["value"]["job"]["parts"][0].get("anchor").is_none());
    // An undo takes the anchor back.
    Registry::new()
        .invoke(&mut ctx, "job.undo", json!({}))
        .unwrap();
    let p = pose_of(&mut ctx, json!({ "part": "block" }));
    assert_eq!(
        p["anchor"],
        json!({ "box": { "x": "max", "y": "max", "z": "max" } })
    );
}

/// A flat drawing's box is flat: its three levels are one point, and nothing panics.
#[test]
fn a_flat_parts_levels_coincide() {
    let mut ctx = session(|_| {});
    let mut seen = Vec::new();
    for z in Along::ALL {
        set_anchor(
            &mut ctx,
            1,
            &Anchor::Box(BoxPoint {
                x: Along::Max,
                y: Along::Mid,
                z,
            }),
        );
        let p = pose_of(&mut ctx, json!({ "part": "plate" }));
        seen.push(v3(&p["point"]));
    }
    assert_eq!(seen, vec![[60.0, 15.0, 0.0]; 3]);
}

/// The position in a setup's workpiece frame: the docs' origin is the stock's top front left
/// corner (0, 0, 21 in the job frame).
#[test]
fn the_position_in_a_workpiece_frame() {
    let mut ctx = session(|_| {});
    set_anchor(
        &mut ctx,
        0,
        &Anchor::Box(BoxPoint {
            x: Along::Mid,
            y: Along::Mid,
            z: Along::Max,
        }),
    );
    let p = pose_of(&mut ctx, json!({ "part": "block", "setup": "top" }));
    assert_eq!(v3(&p["position"]), [50.0, 30.0, -1.0]);
    assert_eq!(p["frame"], json!("top"));
}

/// `place` puts the anchor where it says (in the steps' frame); a turn about the anchor keeps
/// the position; with file zero neither reads the part's file.
#[test]
fn place_and_turn_about_the_anchor() {
    let mut ctx = session(|_| {});
    let top_centre = Anchor::Box(BoxPoint {
        x: Along::Mid,
        y: Along::Mid,
        z: Along::Max,
    });
    set_anchor(&mut ctx, 0, &top_centre);
    let r = Registry::new();
    r.invoke(
        &mut ctx,
        "part.transform",
        json!({ "part": "block", "setup": "top",
        "steps": [{ "place": { "at": [0, 0, 0] } }] }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let p = pose_of(&mut ctx, json!({ "part": "block", "setup": "top" }));
    assert_eq!(v3(&p["position"]), [0.0, 0.0, 0.0]);
    let before = pose_of(&mut ctx, json!({ "part": "block" }));
    r.invoke(
        &mut ctx,
        "part.transform",
        json!({ "part": "block", "steps": [
        { "turn": { "axis": "x", "degrees": 90, "about": "anchor" } },
        { "mirror": { "axis": "y", "about": "anchor" } },
        { "scale": { "factor": 2, "about": "anchor" } }
    ] }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let after = pose_of(&mut ctx, json!({ "part": "block" }));
    assert_eq!(after["position"], before["position"]);
    assert_ne!(after["linear"], before["linear"]);
    // The same on a job whose part file cannot be read: file zero needs none.
    let mut ctx = ctx_with(&[]);
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "job": example_job_with(|_| {}) }),
    )
    .unwrap();
    r.invoke(
        &mut ctx,
        "part.transform",
        json!({ "steps": [
        { "turn": { "axis": "z", "degrees": 90, "about": "anchor" } },
        { "place": { "at": [1, 2, 3] } }
    ] }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        transform(&mut ctx, 0),
        json!([
            [0.0, -1.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 2.0],
            [0.0, 0.0, 1.0, 3.0]
        ])
    );
    // A box anchor there needs the file, and says so.
    set_anchor(&mut ctx, 0, &top_centre);
    assert!(r.invoke(&mut ctx, "part.pose", json!({})).is_err());
}

/// A part with no triangles has no box for its anchor: an error, no panic.
#[test]
fn an_empty_part_has_no_anchor_box() {
    let empty = b"solid e\nendsolid e\n".to_vec();
    let job = example_job_with(|v| {
        v["parts"][0]["source"]["sha256"] = json!(sha256::hex(&empty));
        v["parts"][0]["anchor"] = json!({ "box": { "x": "min", "y": "min", "z": "max" } });
    });
    let mut ctx = ctx_with(&[
        ("j/part.stl", empty),
        ("j/job.json", serde_json::to_vec(&job).unwrap()),
    ]);
    let r = Registry::new();
    r.invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
        .unwrap();
    assert!(r.invoke(&mut ctx, "part.pose", json!({})).is_err());
    assert!(
        r.invoke(
            &mut ctx,
            "part.transform",
            json!({ "steps": [{ "place": { "at": [0, 0, 0] } }] })
        )
        .is_err()
    );
}

/// The posted files' texts and the report of `path`'s job open in a fresh session with
/// `anchor` on every part, calculated.
fn run_with(path: &str, anchor: Option<&Anchor>) -> (Vec<String>, Value) {
    let mut ctx = repo_ctx();
    let r = Registry::new();
    r.invoke(&mut ctx, "job.open", json!({ "path": path }))
        .unwrap();
    if let Some(a) = anchor {
        let n = r.invoke(&mut ctx, "job.get", json!({})).unwrap()["value"]["job"]["parts"]
            .as_array()
            .unwrap()
            .len();
        for i in 0..n {
            set_anchor(&mut ctx, i, a);
        }
    }
    let v = r
        .invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap_or_else(|e| panic!("{e} {:#?}", e.diagnostics));
    let files = v["value"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["text"].as_str().unwrap().to_owned())
        .collect();
    (files, v["value"]["report"].clone())
}

/// The program never depends on the anchor: the corpus pocket's G-code and report are byte for
/// byte the same for every anchor.
#[test]
fn the_gcode_is_the_same_for_every_anchor() {
    let path = "corpus/07-pocket-rect/job.json";
    let base = run_with(path, None);
    assert!(!base.0.is_empty());
    for anchor in anchors() {
        assert_eq!(run_with(path, Some(&anchor)), base, "{anchor:?}");
    }
}

/// Nesting instances compose onto the part's pose, not its anchor: the nest sheet's nine
/// instances give the same program with an anchor on every part.
#[test]
fn instances_are_unaffected_by_the_anchor() {
    let path = "corpus/21-nest-sheet/job.json";
    let base = run_with(path, None);
    for anchor in [
        Anchor::Box(BoxPoint {
            x: Along::Max,
            y: Along::Min,
            z: Along::Max,
        }),
        Anchor::Box(BoxPoint {
            x: Along::Mid,
            y: Along::Mid,
            z: Along::Mid,
        }),
    ] {
        assert_eq!(run_with(path, Some(&anchor)), base, "{anchor:?}");
    }
}

/// An anchor changed after a calculation keeps the judged run: the next `job.run` reuses it
/// and the pipeline does not run again.
#[test]
fn an_anchor_change_keeps_the_judged_run() {
    let mut ctx = repo_ctx();
    let r = Registry::new();
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/07-pocket-rect/job.json" }),
    )
    .unwrap();
    r.invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap();
    let runs = ctx.session.runs.pipeline_runs();
    set_anchor(
        &mut ctx,
        0,
        &Anchor::Box(BoxPoint {
            x: Along::Mid,
            y: Along::Mid,
            z: Along::Max,
        }),
    );
    r.invoke(&mut ctx, "job.run", json!({ "session": true }))
        .unwrap();
    assert_eq!(ctx.session.runs.pipeline_runs(), runs);
    // A move of the part does run it again.
    r.invoke(
        &mut ctx,
        "part.transform",
        json!({ "steps": [{ "move": { "by": [1, 0, 0] } }] }),
    )
    .unwrap();
    let _ = r.invoke(&mut ctx, "job.run", json!({ "session": true }));
    assert_eq!(ctx.session.runs.pipeline_runs(), runs + 1);
}

/// A page anchor (M2m.13): the ruler's marks, 190.7 mm of ticks on a 200 × 28 mm SVG page.
/// `part.pose` gives the page as the box; a `place` puts the page's corner, not the marks', at
/// the point; a DXF without extents has no page, an error at the anchor; a solid's page anchor
/// is refused.
#[test]
fn a_page_anchor_is_a_point_of_the_drawings_page() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200mm\" height=\"28mm\" \
                viewBox=\"0 0 200 28\"><rect x=\"4.65\" y=\"2\" width=\"190.7\" \
                height=\"26\"/></svg>"
        .to_vec();
    let dxf = dxf_loop(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)]);
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "block", "source": { "path": "marks.svg", "sha256": sha256::hex(&svg), "format": "svg" } },
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" } }
        ]);
    });
    let mut ctx = ctx_with(&[
        ("j/marks.svg", svg),
        ("j/plate.dxf", dxf),
        ("j/job.json", serde_json::to_vec(&job).unwrap()),
    ]);
    Registry::new()
        .invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}"));
    let front_left = |page: bool| {
        let p = BoxPoint {
            x: Along::Min,
            y: Along::Min,
            z: Along::Min,
        };
        if page {
            Anchor::Page(p)
        } else {
            Anchor::Box(p)
        }
    };
    // The box: the marks' front left corner.
    set_anchor(&mut ctx, 0, &front_left(false));
    let v = pose_of(&mut ctx, json!({ "part": "block" }));
    assert!(close(v3(&v["point"]), [4.65, 0.0, 0.0]), "{v}");
    // The page: its corner, and the page as the box.
    set_anchor(&mut ctx, 0, &front_left(true));
    let v = pose_of(&mut ctx, json!({ "part": "block" }));
    assert!(close(v3(&v["point"]), [0.0, 0.0, 0.0]), "{v}");
    assert_eq!(v["box"], json!([[0.0, 0.0, 0.0], [200.0, 28.0, 0.0]]));
    let r = Registry::new();
    r.invoke(
        &mut ctx,
        "part.transform",
        json!({ "part": "block", "steps": [{ "place": { "at": [10, 20, 30] } }] }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let t = transform(&mut ctx, 0);
    assert_eq!(
        [&t[0][3], &t[1][3], &t[2][3]].map(|x| x.as_f64().unwrap()),
        [10.0, 20.0, 30.0]
    );
    // The plate's DXF names no extents: no page, an error at its anchor.
    set_anchor(&mut ctx, 1, &front_left(true));
    let e = r
        .invoke(&mut ctx, "part.pose", json!({ "part": "plate" }))
        .unwrap_err();
    assert_eq!(e.code, "invalid_params", "{e}");
    assert!(format!("{e:?}").contains("/parts/1/anchor"), "{e:?}");
    assert!(
        e.message.contains("plate.dxf names no page") && e.message.contains("$EXTMIN"),
        "{e}"
    );
}

/// A drawing whose file changed is `part_changed` at its hash for a page anchor, as for a box
/// anchor: a page never moves silently (the lead's review of M2m.13).
#[test]
fn a_changed_drawing_moves_no_page_silently() {
    let svg = |w: u32| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"28mm\" \
             viewBox=\"0 0 {w} 28\"><rect x=\"4.65\" y=\"2\" width=\"190.7\" \
             height=\"26\"/></svg>"
        )
        .into_bytes()
    };
    let job = example_job_with(|v| {
        v["parts"] = json!([
            { "id": "marks", "source": { "path": "marks.svg", "sha256": sha256::hex(&svg(200)), "format": "svg" },
              "anchor": { "page": { "x": "max", "y": "min", "z": "min" } } }
        ]);
    });
    let pose = |file: Vec<u8>| {
        let mut ctx = ctx_with(&[
            ("j/marks.svg", file),
            ("j/job.json", serde_json::to_vec(&job).unwrap()),
        ]);
        let r = Registry::new();
        r.invoke(&mut ctx, "job.open", json!({ "path": "j/job.json" }))
            .unwrap_or_else(|e| panic!("{e}"));
        r.invoke(&mut ctx, "part.pose", json!({}))
    };
    let v = pose(svg(200)).unwrap_or_else(|e| panic!("{e}"));
    assert!(close(v3(&v["value"]["point"]), [200.0, 0.0, 0.0]), "{v}");
    let e = pose(svg(210)).unwrap_err();
    assert_eq!(e.code, "part_changed", "{e}");
    assert!(format!("{e:?}").contains("/parts/0/source/sha256"), "{e:?}");
}

/// A solid has no page: the edit that gives one a page anchor is refused.
#[test]
fn a_solid_has_no_page_anchor() {
    let page = Anchor::Page(BoxPoint {
        x: Along::Min,
        y: Along::Min,
        z: Along::Min,
    });
    let mut ctx = session(|_| {});
    let e = Registry::new()
        .invoke(
            &mut ctx,
            "job.edit",
            json!({ "patch": [{ "op": "add", "path": "/parts/0/anchor", "value": page }] }),
        )
        .unwrap_err();
    assert!(format!("{e:?}").contains("/parts/0/anchor"), "{e:?}");
}
