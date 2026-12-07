//! Precise out-of-date (M2g.3, the owner's review 4): after an edit only the operations whose
//! plan the engine no longer holds read *out of date* (`toolpath.plans`, asked once per version
//! of the job for a setup whose program is not current); when every plan is held but the
//! program is not current, the program reads *to verify*.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::Queryable;
use crate::view3d::playback_tests::shell_with;
use crate::view3d::playback_tests::two_ops_job;
use serde_json::json;

/// The two facing passes (neither reads the material) calculated.
fn calculated() -> Harness<'static, Shell> {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    assert!(matches!(
        h.state().program_state("top"),
        ProgramState::Judged(_)
    ));
    h
}

/// One `op.update` of the open job, and the shell's read-back, as an editor's apply does.
fn update(h: &mut Harness<'_, Shell>, op: &str, changes: serde_json::Value) {
    h.state_mut()
        .call("op.update", json!({ "id": op, "changes": changes }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
}

fn plans_asked(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == crate::actions::PLANS)
        .count()
}

fn status(h: &Harness<'_, Shell>, op: &str) -> Option<OpStatus> {
    h.state().op_status(op)
}

/// A feed changes no facing pass's plan (only adaptive Z-level reads the feeds,
/// `strategy::reads_feed_cap`): both operations stay verified, the program is to verify, and
/// the job's status, the ribbon and the program's row say so.
#[test]
fn a_feed_change_leaves_the_operations_and_makes_the_program_to_verify() {
    let mut h = calculated();
    // Current: nothing asked.
    assert_eq!(plans_asked(&h), 0);
    update(&mut h, "op-2", json!({ "feeds": { "cut": 900 } }));
    assert_eq!(plans_asked(&h), 1);
    assert_eq!(status(&h, "op-1"), Some(OpStatus::Verified));
    assert_eq!(status(&h, "op-2"), Some(OpStatus::Verified));
    assert_eq!(h.state().program_state("top"), ProgramState::ToVerify);
    assert_eq!(
        ProgramState::ToVerify.status().text,
        "to verify",
        "the program's words"
    );
    let row = h
        .state()
        .tree_row(&label(&Selection::Program("top".into())).unwrap());
    assert_eq!(
        row.and_then(|r| r.status).map(|s| s.text).as_deref(),
        Some("to verify")
    );
    assert!(
        h.state()
            .job_status()
            .starts_with("Job status: all 2 operations up to date, the program to verify"),
        "{}",
        h.state().job_status()
    );
    assert_eq!(h.state().ribbon_primary(), Some("Calculate all"));
    // Export still recalculates first (D61).
    assert!(matches!(
        h.state().export_block(),
        Some(crate::status_bar::ExportBlock::OutOfDate(_))
    ));
    // Drawn again with the same job: not asked again.
    h.run();
    h.state_mut().refresh();
    assert_eq!(plans_asked(&h), 1);
    // Calculated again: current, nothing asked.
    h.get_by_label("Calculate all").click();
    h.run();
    assert!(matches!(
        h.state().program_state("top"),
        ProgramState::Judged(_)
    ));
    h.state_mut().refresh();
    assert_eq!(plans_asked(&h), 1);
}

/// A change its strategy reads marks only that operation out of date, and the program with it;
/// switching an operation off leaves the other (which does not read the material) as it was.
#[test]
fn only_the_operation_whose_plan_changed_is_out_of_date() {
    let mut h = calculated();
    update(
        &mut h,
        "op-2",
        json!({ "kind": { "facing": { "angle": 90 } } }),
    );
    assert_eq!(status(&h, "op-1"), Some(OpStatus::Verified));
    assert_eq!(status(&h, "op-2"), Some(OpStatus::OutOfDate));
    assert_eq!(h.state().program_state("top"), ProgramState::OutOfDate);
    assert_eq!(h.state().out_of_date(), (1, 2));
    // Back as it was: held again (the engine kept the plan).
    update(
        &mut h,
        "op-2",
        json!({ "kind": { "facing": { "angle": 0 } } }),
    );
    assert_eq!(status(&h, "op-2"), Some(OpStatus::Verified));

    let mut h = calculated();
    update(&mut h, "op-1", json!({ "enabled": false }));
    assert_eq!(status(&h, "op-1"), Some(OpStatus::Disabled));
    assert_eq!(status(&h, "op-2"), Some(OpStatus::Verified));
    assert_eq!(h.state().program_state("top"), ProgramState::ToVerify);
}
