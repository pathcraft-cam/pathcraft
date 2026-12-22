//! M2i.10: autosave at the Preferences' interval, only with unsaved edits and never over the
//! job's file, its removal, and the recovery prompt after a crash.

use super::*;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemAutosave;
use crate::harness::MemSettings;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::prefs::PREFS_NAME;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");

struct Fixture {
    h: Harness<'static, Shell>,
    files: SharedHost,
    store: MemAutosave,
}

impl Fixture {
    /// A PathCraft session over the corpus pocket job's files, the autosave `store` and the
    /// stored preferences `prefs`, started with `open` on its command line.
    fn start(store: MemAutosave, files: SharedHost, prefs: Option<&str>, open: &[&str]) -> Self {
        let settings = MemSettings::over(&files);
        if let Some(p) = prefs {
            settings
                .store
                .borrow_mut()
                .insert(PREFS_NAME.into(), p.as_bytes().to_vec());
        }
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine))
            .with_settings(Box::new(settings))
            .with_autosave(Box::new(store.clone()))
            .with_files_to_open(open.iter().map(|p| Ok((*p).to_owned())).collect());
        let mut h = harness_sized(shell, TALL);
        h.run_steps(2);
        Fixture { h, files, store }
    }

    fn new(prefs: Option<&str>) -> Self {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
        Fixture::start(MemAutosave::new(), files, prefs, &[JOB])
    }

    /// The next start over the same files and autosave folder, as after a crash.
    fn next(&self, open: &[&str]) -> Self {
        Fixture::start(self.store.next_session(), self.files.clone(), None, open)
    }

    /// An unsaved edit: the job's name.
    fn rename(&mut self, name: &str) {
        let r = self.h.state_mut().edit(
            "job.edit",
            json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": name }] }),
        );
        assert!(r.is_some(), "{:?}", self.h.state().problem_lines());
        self.h.run();
    }

    /// Lets `seconds` of the UI's clock pass, then runs a frame.
    fn after(&mut self, seconds: f64) {
        let now = self.h.state().now;
        self.h.input_mut().time = Some(now + seconds);
        self.h.run_steps(2);
    }

    fn writes(&self) -> usize {
        self.store.writes.borrow().len()
    }

    fn modified(&self) -> bool {
        self.h.state().ws.job.as_ref().is_some_and(|j| j.modified)
    }

    fn job_name(&self) -> Option<String> {
        self.h
            .state()
            .job()
            .and_then(|j| j["meta"]["name"].as_str().map(str::to_owned))
    }
}

#[test]
fn a_job_is_written_aside_only_with_unsaved_edits_after_the_interval() {
    let mut f = Fixture::new(None);
    assert_eq!(f.job_name().as_deref(), Some("07-pocket-rect"));
    // Nothing unsaved: nothing is written, however long it stays open.
    f.after(3600.0);
    assert_eq!(f.writes(), 0);
    // An edit is written once the default interval (5 minutes) has passed since it.
    f.rename("edited");
    f.after(4.0 * 60.0);
    assert_eq!(f.writes(), 0);
    f.after(61.0);
    assert_eq!(f.writes(), 1);
    let w = f.store.writes.borrow()[0].clone();
    assert_eq!(w.path.as_deref(), Some(JOB));
    assert_eq!(w.job["meta"]["name"], json!("edited"));
    // No change since: no write; the next edit waits its own interval.
    f.after(3600.0);
    assert_eq!(f.writes(), 1);
    f.rename("edited again");
    f.after(299.0);
    assert_eq!(f.writes(), 1);
    f.after(2.0);
    assert_eq!(f.writes(), 2);
    // The file is the store's, never the job's own.
    let file = parse("x", &f.store.own().unwrap()).unwrap();
    assert_eq!(file.job["meta"]["name"], json!("edited again"));
    assert_eq!(file.path.as_deref(), Some(JOB));
    assert_eq!(file.written_unix, 1_800_000_000);
    assert_eq!(f.files.files()[JOB], POCKET_JOB);
}

#[test]
fn the_file_goes_once_nothing_is_unsaved_and_on_exit() {
    let mut f = Fixture::new(None);
    f.rename("edited");
    f.after(301.0);
    assert!(f.store.own().is_some());
    // Saved: the file goes.
    f.h.state_mut().save_job();
    f.h.run();
    assert!(!f.modified());
    assert!(f.store.own().is_none());
    // Undone back to the saved state too.
    f.rename("again");
    f.after(301.0);
    assert!(f.store.own().is_some());
    let _ = f.h.state_mut().edit("job.undo", json!({}));
    f.h.run();
    assert!(!f.modified());
    assert!(f.store.own().is_none());
    // A clean exit removes it, unsaved edits or not (closing asked about them first).
    f.rename("once more");
    f.after(301.0);
    assert!(f.store.own().is_some());
    f.h.state_mut().exit();
    assert!(f.store.own().is_none());
    // A job replaced with Don't save by one without unsaved edits: the file goes.
    let mut f = Fixture::new(None);
    f.rename("edited");
    f.after(301.0);
    assert!(f.store.own().is_some());
    let _ =
        f.h.state_mut()
            .edit("job.open", json!({ "path": JOB, "discard": true }));
    f.h.run();
    assert!(!f.modified());
    assert!(f.store.own().is_none());
}

#[test]
fn the_interval_comes_from_the_preferences_and_off_writes_nothing() {
    let mut f = Fixture::new(Some(
        r#"{"schema": "pathcraft.prefs/1", "autosave_minutes": 1}"#,
    ));
    f.rename("edited");
    f.after(59.0);
    assert_eq!(f.writes(), 0);
    f.after(2.0);
    assert_eq!(f.writes(), 1);
    let mut f = Fixture::new(Some(
        r#"{"schema": "pathcraft.prefs/1", "autosave_minutes": 0}"#,
    ));
    f.rename("edited");
    f.after(24.0 * 3600.0);
    assert_eq!(f.writes(), 0);
    assert!(f.store.files.borrow().is_empty());
}

#[test]
fn a_failed_write_is_one_warning() {
    let mut f = Fixture::new(None);
    *f.store.fail.borrow_mut() = Some("disk full".into());
    f.rename("edited");
    f.after(301.0);
    f.rename("again");
    f.after(301.0);
    let warnings: Vec<_> =
        f.h.state()
            .problem_lines()
            .into_iter()
            .filter(|l| l.contains("autosaved"))
            .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("disk full"), "{warnings:?}");
    // Saved, then edited again: a write that fails again is said again.
    f.h.state_mut().save_job();
    f.h.run();
    f.rename("third");
    f.after(301.0);
    let warnings =
        f.h.state()
            .messages()
            .all()
            .filter(|m| m.code == code::AUTOSAVE_FAILED)
            .count();
    assert_eq!(warnings, 2);
}

#[test]
fn after_a_crash_the_job_is_recovered_unsaved_for_its_file() {
    let mut f = Fixture::new(None);
    f.rename("edited");
    f.after(301.0);
    let old = f.store.slot.clone();
    *f.store.now.borrow_mut() += 12 * 60;
    // A crash: no exit, the file stays. The next start offers it, before the job on its
    // command line opens.
    let mut g = f.next(&[JOB]);
    drop(f);
    let offer = g.h.state().recovery_offer().cloned().unwrap();
    assert_eq!(offer.id, old);
    assert_eq!(offer.name(), "edited");
    assert!(g.h.state().job().is_none());
    for text in [
        "edited",
        &format!("File: {JOB}"),
        "Written 2027-01-15 08:00 UTC (12 minutes ago)",
    ] {
        g.h.get_by_label(text);
    }
    Script::new(&mut g.h).click(RECOVER);
    g.h.run_steps(2);
    assert!(g.h.state().recovery_offer().is_none());
    assert_eq!(g.job_name().as_deref(), Some("edited"));
    assert!(g.modified());
    let path = g.h.state().ws.job.as_ref().and_then(|j| j.path.clone());
    assert_eq!(path.as_deref(), Some(JOB));
    // Written at once as this session's file; the old one is gone.
    assert!(g.store.own().is_some());
    assert!(!g.store.files.borrow().contains_key(&old));
    // The job file on the command line waited for the answer; it would replace the
    // recovered job's unsaved edits, so the prompt asks first.
    assert!(g.h.state().unsaved_prompt().is_some());
    Script::new(&mut g.h).click(crate::basics::CANCEL);
    assert_eq!(g.job_name().as_deref(), Some("edited"));
    // Save writes the job's own file, and the autosave goes.
    g.h.state_mut().save_job();
    g.h.run();
    let saved = String::from_utf8(g.files.files()[JOB].clone()).unwrap();
    assert!(saved.contains("\"edited\""), "{saved}");
    assert!(g.store.files.borrow().is_empty());
}

#[test]
fn discard_removes_the_file_and_later_keeps_it() {
    let mut f = Fixture::new(None);
    f.rename("edited");
    f.after(301.0);
    let old = f.store.slot.clone();
    // Later: nothing opens, the file stays and is offered again at the next start.
    let mut g = f.next(&[]);
    Script::new(&mut g.h).click(LATER);
    assert!(g.h.state().recovery_offer().is_none());
    assert!(g.h.state().job().is_none());
    assert!(g.store.files.borrow().contains_key(&old));
    let mut k = g.next(&[]);
    assert_eq!(
        k.h.state().recovery_offer().map(|o| o.id.clone()),
        Some(old.clone())
    );
    // Discard: the file goes, and nothing opens.
    Script::new(&mut k.h).click(DISCARD);
    assert!(k.h.state().job().is_none());
    assert!(k.store.files.borrow().is_empty());
    let n = k.next(&[]);
    assert!(n.h.state().recovery_offer().is_none());
}

#[test]
fn several_files_are_offered_one_at_a_time_oldest_first() {
    let store = MemAutosave::new();
    let job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    for (id, name, at) in [("b.json", "newer", 200), ("a.json", "older", 100)] {
        let mut j = job.clone();
        j["meta"]["name"] = json!(name);
        let snap = Snapshot { job: j, path: None };
        store
            .files
            .borrow_mut()
            .insert(id.into(), snap.to_bytes(at).unwrap());
    }
    let files = SharedHost::with(&[
        (JOB, POCKET_JOB),
        (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
    ]);
    let mut f = Fixture::start(store.next_session(), files, None, &[]);
    assert_eq!(f.h.state().recovery_offer().unwrap().name(), "older");
    f.h.get_by_label("Not saved to a file yet");
    Script::new(&mut f.h).click(LATER);
    assert_eq!(f.h.state().recovery_offer().unwrap().name(), "newer");
    Script::new(&mut f.h).click(RECOVER);
    assert_eq!(f.job_name().as_deref(), Some("newer"));
    let path = f.h.state().ws.job.as_ref().and_then(|j| j.path.clone());
    assert_eq!(path, None);
    assert!(f.modified());
    assert!(f.store.files.borrow().contains_key("a.json"));
    assert!(!f.store.files.borrow().contains_key("b.json"));
}

/// After one recovery the other files wait for the next start (review of #590): recovering a
/// second would replace the first's unsaved edits, whose file is already gone.
#[test]
fn after_one_recovery_the_others_wait_for_the_next_start() {
    let store = MemAutosave::new();
    let job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    for (id, name, at) in [("a.json", "first", 100), ("b.json", "second", 200)] {
        let mut j = job.clone();
        j["meta"]["name"] = json!(name);
        let snap = Snapshot {
            job: j,
            path: Some(JOB.into()),
        };
        store
            .files
            .borrow_mut()
            .insert(id.into(), snap.to_bytes(at).unwrap());
    }
    let files = SharedHost::with(&[
        (JOB, POCKET_JOB),
        (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
    ]);
    let mut f = Fixture::start(store.next_session(), files, None, &[]);
    Script::new(&mut f.h).click(RECOVER);
    assert_eq!(f.job_name().as_deref(), Some("first"));
    assert!(f.h.state().recovery_offer().is_none());
    let notices = f.h.state().notices().join("\n");
    assert!(
        notices.contains("1 more autosave file(s) wait"),
        "{notices}"
    );
    // The first's edits are this session's file; the second's file is untouched.
    let own = parse("x", &f.store.own().unwrap()).unwrap();
    assert_eq!(own.job["meta"]["name"], json!("first"));
    assert!(f.store.files.borrow().contains_key("b.json"));
    assert!(!f.store.files.borrow().contains_key("a.json"));
    // A crash now: the next start offers both, the second's and the recovered first's.
    let mut g = f.next(&[]);
    let mut names = vec![g.h.state().recovery_offer().unwrap().name()];
    Script::new(&mut g.h).click(LATER);
    names.push(g.h.state().recovery_offer().unwrap().name());
    names.sort();
    assert_eq!(names, ["first", "second"]);
}

#[test]
fn what_the_store_could_not_do_at_start_is_a_notice() {
    let store = MemAutosave::new().next_session();
    store
        .failures
        .borrow_mut()
        .push("1-1.lock: permission denied".into());
    let files = SharedHost::with(&[
        (JOB, POCKET_JOB),
        (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
    ]);
    let f = Fixture::start(store, files, None, &[]);
    let notices = f.h.state().notices().join("\n");
    assert!(
        notices.contains("the autosave folder: 1-1.lock: permission denied"),
        "{notices}"
    );
    assert!(
        !f.h.state()
            .messages()
            .all()
            .any(|m| m.code == code::AUTOSAVE_FAILED)
    );
}

#[test]
fn a_file_that_cannot_be_recovered_is_a_notice_and_is_kept_aside() {
    let store = MemAutosave::new();
    let job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    let mut bad_job = job.clone();
    bad_job["setups"] = json!("not a list");
    let bad = Snapshot {
        job: bad_job,
        path: Some(JOB.into()),
    };
    for (id, bytes) in [
        ("garbage.json", b"{ not json".to_vec()),
        ("other.json", br#"{"schema": "pathcraft.prefs/1"}"#.to_vec()),
        (
            "nojob.json",
            br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "path": null}"#.to_vec(),
        ),
        ("huge.json", b"{}".to_vec()),
        ("invalid.json", bad.to_bytes(5).unwrap()),
    ] {
        store.files.borrow_mut().insert(id.into(), bytes);
    }
    store
        .unreadable
        .borrow_mut()
        .insert("huge.json".into(), "larger than 16785408 bytes".into());
    let files = SharedHost::with(&[
        (JOB, POCKET_JOB),
        (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
    ]);
    let mut f = Fixture::start(store.next_session(), files, None, &[]);
    let notices = f.h.state().notices().join("\n");
    for (id, why) in [
        ("garbage.json", "not valid JSON"),
        ("other.json", "not a pathcraft.autosave/1 file"),
        ("nojob.json", "holds no job"),
        ("huge.json", "larger than 16785408 bytes"),
    ] {
        assert!(
            notices.contains(&format!("({id}) cannot be recovered: "))
                && notices.contains(why)
                && notices.contains(&format!("kept as {id}.bad")),
            "{id}: {notices}"
        );
    }
    // Kept aside, not deleted unread.
    let kept: Vec<String> = f.store.files.borrow().keys().cloned().collect();
    assert_eq!(
        kept,
        [
            "garbage.json.bad",
            "huge.json.bad",
            "invalid.json",
            "nojob.json.bad",
            "other.json.bad"
        ]
    );
    // A job the engine does not open: an error when recovered, and the file is kept aside.
    assert_eq!(f.h.state().recovery_offer().unwrap().id, "invalid.json");
    Script::new(&mut f.h).click(RECOVER);
    assert!(f.h.state().job().is_none());
    let problems = f.h.state().problem_lines().join("\n");
    assert!(problems.contains("kept as invalid.json.bad"), "{problems}");
    assert!(f.store.files.borrow().contains_key("invalid.json.bad"));
    // Nothing is offered again.
    let n = f.next(&[]);
    assert!(n.h.state().recovery_offer().is_none());
}

#[test]
fn malformed_bytes_never_panic() {
    for bytes in [
        &b""[..],
        b"null",
        b"[]",
        br#"{"schema": "pathcraft.autosave/1"}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": -1, "job": {}}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": 1e300, "job": {}}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "path": 3, "job": {}}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "path": "", "job": {}}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "path": "a\nb", "job": {}}"#,
        br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "job": []}"#,
    ] {
        assert!(
            parse("x", bytes).is_err(),
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
    let ok = br#"{"schema": "pathcraft.autosave/1", "written_unix": 1, "path": null, "job": {}}"#;
    assert!(parse("x", ok).is_ok());
}

#[test]
fn times_are_shown_in_utc_and_how_long_ago() {
    assert_eq!(utc_text(0), "1970-01-01 00:00 UTC");
    assert_eq!(utc_text(951_782_400), "2000-02-29 00:00 UTC");
    assert_eq!(utc_text(1_800_000_000), "2027-01-15 08:00 UTC");
    assert_eq!(utc_text(4_102_444_799), "2099-12-31 23:59 UTC");
    assert!(utc_text(u64::MAX).ends_with(" UTC"));
    assert_eq!(
        ago_text(100, Some(130)).as_deref(),
        Some("less than a minute ago")
    );
    assert_eq!(ago_text(100, Some(160)).as_deref(), Some("1 minute ago"));
    assert_eq!(ago_text(0, Some(7300)).as_deref(), Some("2 hours ago"));
    assert_eq!(ago_text(0, Some(3 * 86_400)).as_deref(), Some("3 days ago"));
    assert_eq!(ago_text(200, Some(100)), None);
    assert_eq!(ago_text(200, None), None);
}
