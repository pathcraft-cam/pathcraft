//! M2l.17: a setup's view dims the parts none of its operations, its stock or its
//! `verify_part` uses. Corpus 47's job holds both inlay boards: `pocket-board` carves
//! `design`, `plug-board` carves `design-mirrored`, and each setup's view shows both parts.

use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use serde_json::Value;
use serde_json::json;

const JOB: &[u8] = include_bytes!("../../../corpus/47-inlay-pocket/job.json");
const DXF: &[u8] = include_bytes!("../../../corpus/47-inlay-pocket/part.dxf");

/// Corpus 47, changed by `edit`, open.
fn inlay_with(edit: impl Fn(&mut Value)) -> Harness<'static, Shell> {
    let mut job: Value = serde_json::from_slice(JOB).unwrap();
    edit(&mut job);
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        job.to_string().into_bytes(),
    );
    host.files
        .insert(crate::abs!("/w/part.dxf").into(), DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

fn dimmed(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().view.parts_dimmed().to_vec()
}

/// Each board's view dims the design the other board carves, follows an operation moved onto
/// another part, and dims nothing once the setup names no part.
#[test]
fn a_setup_dims_the_parts_it_does_not_use() {
    let mut h = inlay_with(|_| {});
    Script::new(&mut h).click("Setup pocket-board");
    assert_eq!(dimmed(&h), ["design-mirrored"]);
    Script::new(&mut h).click("Setup plug-board");
    assert_eq!(dimmed(&h), ["design"]);
    // The pocket board alone, its carving moved onto the mirrored design: the board uses
    // that one.
    let h = inlay_with(|j| {
        j["setups"].as_array_mut().unwrap().truncate(1);
        j["setups"][0]["operations"][2]["geometry"]["part"] = json!("design-mirrored");
    });
    assert_eq!(dimmed(&h), ["design"]);
    // A setup that names no part uses them all.
    let h = inlay_with(|j| {
        j["setups"].as_array_mut().unwrap().truncate(1);
        j["setups"][0]["operations"] = json!([]);
    });
    assert!(dimmed(&h).is_empty(), "{:?}", dimmed(&h));
}

/// The example's notes name the plug's setup, so it can be found in the job tree.
#[test]
fn the_inlay_examples_notes_name_the_plug_setup() {
    let job: Value = serde_json::from_slice(JOB).unwrap();
    let notes = job["meta"]["notes"].as_str().unwrap();
    assert!(notes.contains("plug-board"), "{notes}");
    assert!(notes.contains("pocket-board"), "{notes}");
}
