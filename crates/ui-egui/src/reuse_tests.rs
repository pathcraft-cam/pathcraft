//! UI test of M2e.11 (`engine::reuse`): a calculation runs the pipeline once. The commands a
//! failing calculation runs after `job.run` for its findings and the 3D view (`sim.render_png`,
//! `sim.stock`) and an export after a calculation take the engine's judged run, so the
//! generate-post-verify pipeline runs once per calculation, never again for looking or writing.

use crate::Dispatch;
use crate::Shell;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::dispatch;
use crate::bottom_tests::open;
use crate::harness::EngineDispatch;
use crate::harness::FakeDialog;
use crate::harness::pick_file;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// The engine, shared with the test so it can count the session's pipeline runs.
struct Shared(Rc<RefCell<EngineDispatch>>);

impl Dispatch for Shared {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        self.0.borrow_mut().invoke(id, params)
    }
}

#[test]
fn a_calculation_runs_the_pipeline_once_for_its_view_and_its_export() {
    let files = block_files();
    let engine = Rc::new(RefCell::new(dispatch(&files)));
    let runs = || engine.borrow().ctx.session.runs.pipeline_runs();
    let shell = Shell::new(Box::new(Shared(Rc::clone(&engine))))
        .with_dialog(Box::new(FakeDialog::default()));
    let mut h = crate::harness::harness_sized(shell, [1400.0, 1000.0]);
    open(&mut h, block_job(100.0, false));

    // A passing calculation, then its export: one run, the files it judged written.
    click(&mut h, "Calculate all");
    assert!(h.state().verdict("top").unwrap().passed());
    assert_eq!(runs(), 1);
    click(&mut h, "Export");
    let from = h.state().log().len();
    pick_file(&mut h, "Export G-code…", "/out/block.nc");
    assert!(h.state().log()[from..].iter().any(|r| r.id == "job.run"));
    assert_eq!(files.written(), ["/out/block.nc"]);
    assert_eq!(runs(), 1, "the export reused the calculation");

    // A clamp in the facing passes' way: the oracle fails the program.
    let clamp = json!([{ "name": "clamp", "shape": { "box": { "min": [102, 20, 0], "max": [112, 40, 25] } } }]);
    let added = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures", "value": clamp }] }),
    );
    assert!(added.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    let from = h.state().log().len();
    click(&mut h, "Calculate all");
    let ran: Vec<&str> = h.state().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    let at = ran.iter().position(|id| *id == "job.run").unwrap();
    assert_eq!(ran[at..at + 3], ["job.run", "sim.render_png", "sim.stock"]);
    assert!(!h.state().verdict("top").unwrap().passed());
    // The findings and the failing program in the 3D view came from that one run.
    assert_eq!(
        runs(),
        2,
        "sim.render_png and sim.stock ran no second pipeline"
    );
    assert!(h.state().view().failed().is_some());
    assert!(
        h.state()
            .verify_report()
            .unwrap()
            .count(crate::findings::Level::Block)
            > 0
    );
}
