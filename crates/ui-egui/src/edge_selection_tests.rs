//! M2j.17 through the headless harness: a chamfer's *Select geometry* on a STEP part picks its
//! B-rep edges in the 3D view. A click on an edge adds its whole chain round the flat face
//! above it (the top's outline), a second click removes it; an edge with no flat face above it
//! picks nothing and the banner says why. *Done* puts the edges into the editor's form with the
//! file they count in and *Apply* sends one command. On a drawing the same chamfer chooses
//! contours as before.

use crate::Shell;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::harness::solid_edge_pos;
use crate::view3d::filter::PickKind;
use egui::Modifiers;
use pathcraft_engine::sha256;
use pathcraft_import::step::Limits;
use pathcraft_mesh::stl::Units;
use serde_json::Value;
use serde_json::json;

fn step_box() -> Vec<u8> {
    pathcraft_import::step::box_file([100.0, 60.0, 20.0], false).into_bytes()
}

/// The box's edges whose every point lies at height `z` (its top at 20, its bottom at 0), and
/// those that run up a corner, by index.
fn edges_where(f: impl Fn(&[f64]) -> bool) -> Vec<usize> {
    let bytes = step_box();
    let (m, report) =
        pathcraft_import::step::read(&bytes, Units::Millimetres, Limits::default()).unwrap();
    report
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let zs: Vec<f64> = e
                .vertices
                .iter()
                .map(|&v| m.vertices()[v as usize].z)
                .collect();
            f(&zs)
        })
        .map(|(i, _)| i)
        .collect()
}

fn top() -> Vec<usize> {
    edges_where(|zs| zs.iter().all(|&z| z == 20.0))
}

fn bottom() -> Vec<usize> {
    edges_where(|zs| zs.iter().all(|&z| z == 0.0))
}

fn vertical() -> Vec<usize> {
    edges_where(|zs| zs.contains(&0.0) && zs.contains(&20.0))
}

/// The corpus block job as a STEP box in a stock as high as the box, with a 90° chamfer mill and
/// a chamfer `bevel` 1 mm wide on its part, whose job file picks one bottom edge (valid in the
/// format, though no chamfer's edge: a chamfer on a 3D part picks faces or edges).
fn job() -> Value {
    let bytes = step_box();
    let mut v: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/01-block/job.json")).unwrap();
    v["parts"][0]["source"] =
        json!({ "path": "block.step", "sha256": sha256::hex(&bytes), "format": "step" });
    v["setups"][0]["stock"]["shape"]["box"]["max"] = json!([100, 60, 20]);
    v["tools"][0]["tool"]["cutter"] =
        json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 1 });
    v["tools"][0]["tool"]["center_cutting"] = json!(true);
    v["setups"][0]["operations"] = json!([{
        "id": "bevel", "tool": "flat6", "kind": { "chamfer": { "width": 1 } },
        "geometry": {
            "select": { "edges": [bottom()[0]] }, "faces_sha256": sha256::hex(&bytes)
        },
        "feeds": { "rpm": 18000, "cut": 800, "plunge": 300 }
    }]);
    v
}

fn open() -> Harness<'static, Shell> {
    open_with(job())
}

/// [`open`] with `job` for the job file; the view loaded unless `load` is false.
fn host_with(job: &Value) -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        serde_json::to_vec(job).unwrap(),
    );
    host.files.insert(
        format!("{}/w/block.step", crate::harness::DRIVE),
        step_box(),
    );
    host
}

fn open_with(job: Value) -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(host_with(&job)), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation bevel");
    h
}

fn chosen(h: &Harness<'_, Shell>) -> Option<Vec<usize>> {
    h.state().geometry_mode().map(|m| m.chosen.clone())
}

fn click_edge(s: &mut Script<'_, '_>, edge: usize) {
    let pos = solid_edge_pos(s.h.state_mut(), "block", edge)
        .unwrap_or_else(|| panic!("edge {} is not in front", edge + 1));
    s.click_at("click an edge in the 3D view", pos, Modifiers::NONE);
}

fn edits(h: &Harness<'_, Shell>) -> Vec<(String, Value)> {
    let ids = ["job.edit", "op.update", "op.add"];
    h.state()
        .log()
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

/// On a STEP part the chamfer's mode picks edges: the box's twelve, those of the job chosen,
/// edges alone (no chip: the part has no contours), and nothing is run.
#[test]
fn select_geometry_starts_the_mode_on_the_parts_edges() {
    let mut h = open();
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().unwrap().clone();
    assert!(m.edges, "{m:?}");
    assert_eq!(m.count, 12);
    assert_eq!(m.chosen, vec![bottom()[0]]);
    assert!(m.chips().is_empty());
    assert!(m.choosing().allows(PickKind::Edge));
    assert_eq!(m.nouns(), ("edge", "edges"));
    assert_eq!(m.faces.as_deref(), Some(sha256::hex(&step_box()).as_str()));
    assert_eq!(s.h.state().log().len(), before);
}

/// A click on a top edge picks the top's whole outline, its four edges; a second click on any
/// of them removes the four. A vertical edge (no flat face above it) picks nothing, and the
/// banner says why until the next click; the job's bottom edge, chosen but no chamfer's, is
/// removed alone by a click.
#[test]
fn a_click_picks_the_chain_round_the_top() {
    let top = top();
    let b = bottom()[0];
    assert_eq!(top.len(), 4, "{top:?}");
    let with_b = |mut v: Vec<usize>| {
        v.push(b);
        v.sort_unstable();
        v
    };
    let mut h = open();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_edge(&mut s, top[0]);
    assert_eq!(chosen(s.h), Some(with_b(top.clone())));
    click_edge(&mut s, top[2]);
    assert_eq!(chosen(s.h), Some(vec![b]));
    let up = vertical()
        .into_iter()
        .find(|&e| solid_edge_pos(s.h.state_mut(), "block", e).is_some())
        .expect("a vertical edge in front");
    click_edge(&mut s, up);
    assert_eq!(chosen(s.h), Some(vec![b]));
    let note = s.shell().geometry_mode().unwrap().refused.clone();
    assert!(
        note.as_deref()
            .is_some_and(|n| n.contains("where a wall meets the flat face above it")),
        "{note:?}"
    );
    click_edge(&mut s, top[1]);
    assert_eq!(chosen(s.h), Some(with_b(top.clone())));
    assert_eq!(s.shell().geometry_mode().unwrap().refused, None);
    if solid_edge_pos(s.h.state_mut(), "block", b).is_some() {
        click_edge(&mut s, b);
        assert_eq!(chosen(s.h), Some(top));
    }
}

/// *Done* puts the edges into the form with the file they count in, *Apply* sends them in one
/// `op.update`, and the job stays valid; *Select geometry* again starts from them.
#[test]
fn done_and_apply_store_the_edges_with_their_file() {
    let top = top();
    let hash = sha256::hex(&step_box());
    let mut h = open();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_edge(&mut s, top[0]);
    // The job's bottom edge goes: it is no chamfer's.
    if let Some(m) = s.h.state_mut().geometry_mode.as_mut() {
        m.chosen.retain(|e| top.contains(e));
    }
    s.click(DONE);
    assert!(s.shell().geometry_mode().is_none());
    assert!(edits(s.h).is_empty());
    s.click("Apply operation");
    let stored = json!({ "select": { "edges": top }, "faces_sha256": hash });
    assert_eq!(
        edits(s.h),
        [(
            "op.update".to_owned(),
            // The file was the job's already: only the selection changes.
            json!({ "id": "bevel", "changes": { "geometry": { "select": { "edges": top } } } })
        )]
    );
    assert_eq!(
        s.h.state().job().unwrap()["setups"][0]["operations"][0]["geometry"],
        stored
    );
    let v =
        s.h.state_mut()
            .call("job.validate", json!({ "session": true }));
    assert!(v.is_ok(), "{v:?}");
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(top));
}

/// Edges of the job past the part's twelve are kept, never dropped (rule 2): the mode starts
/// with them chosen, the banner names them, and Done writes them back for the engine to refuse.
#[test]
fn edges_past_the_parts_are_kept_and_named() {
    let mut j = job();
    j["setups"][0]["operations"][0]["geometry"]["select"]["edges"] = json!([bottom()[0], 40]);
    let mut h = open_with(j);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().unwrap().clone();
    assert_eq!(m.chosen, vec![bottom()[0], 40]);
    let note = m.past.unwrap();
    assert!(note.contains("edge 41 past the part's 12"), "{note}");
    click_edge(&mut s, top()[0]);
    s.click(DONE);
    s.click("Apply operation");
    let sent = edits(s.h);
    let edges = &sent.last().unwrap().1["changes"]["geometry"]["select"]["edges"];
    assert!(edges.as_array().unwrap().contains(&json!(40)), "{sent:?}");
}

/// While the 3D view has not loaded, a chamfer on the job's only part cannot tell edges from
/// contours: *Select geometry* says the view is loading, not that the part is no drawing.
#[test]
fn select_geometry_waits_for_the_view() {
    let j = job();
    let mut h = harness_sized(shell_with(host_with(&j)), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    assert!(h.state().view().pick_scene().is_none());
    let op = j["setups"][0]["operations"][0].clone();
    let why = h.state().choose_why_not("op:bevel", &op).unwrap();
    assert!(why.contains("still loading"), "{why}");
}

/// A chamfer on a STEP part picks faces (its bands of slopes, M2j.11) when its job selects
/// faces: the mode keeps them and never turns them into edges; without a faces selection it
/// picks the part's edges.
#[test]
fn a_chamfer_whose_job_selects_faces_keeps_them() {
    let mut v = job();
    v["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "faces": [0] });
    let mut h = open_with(v);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().unwrap().clone();
    assert!(!m.edges, "{m:?}");
    assert_eq!(m.count, 6);
    assert_eq!(m.chosen, vec![0]);
    assert!(m.choosing().allows(PickKind::Face));
    assert!(!m.choosing().allows(PickKind::Edge));
}
