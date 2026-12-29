//! M2i.12: the defaults of a new job.

use super::*;
use crate::Shell;
use crate::files::FileKind;
use crate::files::RECENT_NAME;
use crate::files::RecentFiles;
use crate::form::Form;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::prefs::APPLY;
use crate::prefs::PREFERENCES;
use crate::prefs::PREFS_NAME;
use crate::prefs::PREFS_SCHEMA;
use crate::prefs::Prefs;
use crate::prefs::new_op::SOURCE;

const JOB: &str = crate::abs!("/w/job.json");
const POCKET_JOB: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/job.json");
const POCKET_DXF: &[u8] = include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf");

const CORNER: OriginPref = OriginPref::Corner {
    x: "max",
    y: "min",
    z: "top",
};

fn with(f: impl FnOnce(&mut Prefs)) -> Vec<u8> {
    let mut p = Prefs::default();
    f(&mut p);
    p.to_bytes()
}

/// The shell over corpus 07 at [`JOB`] with `prefs` and `recent` in its settings store; no job
/// open unless the preferences open one.
fn shell(prefs: Option<&[u8]>, recent: Option<&str>) -> Harness<'static, Shell> {
    shell_args(prefs, recent, Vec::new())
}

/// [`shell_args`] with an autosave store holding `left`, files a PathCraft that did not close
/// left behind.
fn shell_left(
    prefs: Option<&[u8]>,
    recent: Option<&str>,
    args: Vec<Result<String, String>>,
    left: &[(&str, Vec<u8>)],
) -> Harness<'static, Shell> {
    let store = crate::harness::MemAutosave::new();
    for (id, bytes) in left {
        store
            .files
            .borrow_mut()
            .insert((*id).to_owned(), bytes.clone());
    }
    shell_built(prefs, recent, args, Some(store))
}

fn shell_args(
    prefs: Option<&[u8]>,
    recent: Option<&str>,
    args: Vec<Result<String, String>>,
) -> Harness<'static, Shell> {
    shell_built(prefs, recent, args, None)
}

/// [`shell`] started with `args` named on the command line and an autosave store.
fn shell_built(
    prefs: Option<&[u8]>,
    recent: Option<&str>,
    args: Vec<Result<String, String>>,
    store: Option<crate::harness::MemAutosave>,
) -> Harness<'static, Shell> {
    let files = SharedHost::with(&[(JOB, POCKET_JOB), (crate::abs!("/w/part.dxf"), POCKET_DXF)]);
    let settings = MemSettings::over(&files);
    if let Some(p) = prefs {
        settings
            .store
            .borrow_mut()
            .insert(PREFS_NAME.into(), p.to_vec());
    }
    if let Some(path) = recent {
        let mut list = RecentFiles::default();
        list.add(path, FileKind::Job);
        settings
            .store
            .borrow_mut()
            .insert(RECENT_NAME.into(), list.to_bytes());
    }
    let engine = EngineDispatch::over(Box::new(files), library());
    let mut shell = Shell::new(Box::new(engine))
        .with_settings(Box::new(settings))
        .with_files_to_open(args);
    if let Some(store) = store {
        shell = shell.with_autosave(Box::new(store));
    }
    let mut h = harness_sized(shell, TALL);
    h.run();
    h
}

/// The shell with the job open.
fn opened(prefs: Option<&[u8]>) -> Harness<'static, Shell> {
    let mut h = shell(prefs, None);
    let r = h
        .state_mut()
        .call("job.open", json!({ "path": JOB, "discard": true }));
    assert!(r.is_ok(), "{r:?}");
    h.state_mut().refresh();
    h.run();
    h
}

fn setup_form<'a>(h: &'a Harness<'_, Shell>) -> &'a Form {
    h.state()
        .ws
        .forms
        .get("new-setup")
        .expect("the new setup's editor")
}

#[test]
fn the_new_job_defaults_round_trip() {
    for origin in OriginPref::all() {
        let bytes = with(|p| {
            p.origin = Some(origin);
            p.fit_margin = Some(2.5);
            p.open_last = true;
        });
        let (p, problems) = Prefs::parse(&bytes);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            (p.origin, p.fit_margin, p.open_last),
            (Some(origin), Some(2.5), true)
        );
        assert_eq!(OriginPref::of_key(&origin.key()), Some(origin));
    }
    let v: Value = serde_json::from_slice(&with(|p| {
        p.origin = Some(CORNER);
        p.fit_margin = Some(2.5);
        p.open_last = true;
    }))
    .unwrap();
    assert_eq!(
        v["new_job"],
        json!({
            "origin": { "stock_corner": { "x": "max", "y": "min", "z": "top" } },
            "fit_margin": 2.5,
            "open_last": true,
        })
    );
    // Unset: no `new_job`, as before M2i.12.
    let v: Value = serde_json::from_slice(&Prefs::default().to_bytes()).unwrap();
    assert!(v.get("new_job").is_none(), "{v}");
    assert_eq!(OriginPref::all().len(), 9);
}

/// Each value that is not what its member holds is one problem, that default unset; a part
/// point or an explicit origin belongs to a job, not the preferences.
#[test]
fn a_bad_new_job_default_is_a_problem_and_left_unset() {
    let bad = [
        (
            "origin",
            json!({ "part_point": { "part": "p", "point": [0, 0, 0] } }),
        ),
        ("origin", json!({ "explicit": [0, 0, 0] })),
        (
            "origin",
            json!({ "stock_corner": { "x": "mid", "y": "min", "z": "top" } }),
        ),
        ("origin", json!("stock_corner")),
        ("fit_margin", json!(-1)),
        ("fit_margin", json!(5000)),
        ("fit_margin", json!("2")),
        ("open_last", json!("yes")),
    ];
    for (key, x) in bad {
        let file = json!({ "schema": PREFS_SCHEMA, "new_job": { key: x } });
        let (p, problems) = Prefs::parse(file.to_string().as_bytes());
        assert_eq!(problems.len(), 1, "{key} {x}: {problems:?}");
        assert_eq!(p, Prefs::default(), "{key} {x}");
    }
}

/// The margin typed in the dialog: in its units, exactly × 25.4 from inches; empty is none.
#[test]
fn the_margin_reads_in_the_dialogs_units() {
    assert_eq!(read_margin("", Units::Mm), Ok(None));
    assert_eq!(read_margin(" 3 ", Units::Mm), Ok(Some(3.0)));
    assert_eq!(read_margin("0.5", Units::Inch), Ok(Some(0.5 * 25.4)));
    for bad in ["-1", "x", "2000"] {
        assert!(read_margin(bad, Units::Mm).is_err(), "{bad}");
    }
}

/// A new setup starts with the preferences' origin, the field saying so while it keeps it;
/// *Add* writes it into the job. Without the preference the origin is asked for, as before.
#[test]
fn a_new_setup_starts_from_the_preferences_origin() {
    let mut h = opened(Some(&with(|p| {
        p.origin = Some(CORNER);
        p.material = Some(crate::prefs::StockMaterial::Aluminium);
    })));
    Script::new(&mut h).click("Add setup");
    let form = setup_form(&h);
    assert_eq!(
        form.values.get("/wcs/origin#").map(String::as_str),
        Some("stock_corner")
    );
    assert_eq!(
        form.values
            .get("/wcs/origin/stock_corner/x")
            .map(String::as_str),
        Some("max")
    );
    assert!(!form.changed());
    assert!(h.query_all_by_label_contains(SOURCE).count() >= 1);
    // Another corner picked: the line goes.
    if let Some(f) = h.state_mut().ws.forms.get_mut("new-setup") {
        f.values
            .insert("/wcs/origin/stock_corner/x".into(), "min".into());
    }
    h.run();
    assert_eq!(h.query_all_by_label_contains(SOURCE).count(), 0);
    if let Some(f) = h.state_mut().ws.forms.get_mut("new-setup") {
        f.values
            .insert("/wcs/origin/stock_corner/x".into(), "max".into());
    }
    h.run();
    let mut s = Script::new(&mut h);
    for (axis, size) in [("x", "100"), ("y", "80"), ("z", "15")] {
        s.type_into(&format!("Stock size (mm) {axis}"), size);
    }
    s.type_into("Setup name", "side");
    s.click("Add the setup");
    let job = h.state().job().expect("job").clone();
    assert_eq!(
        job["setups"][1]["wcs"]["origin"],
        CORNER.to_value(),
        "{:?}",
        h.state().problem_lines()
    );
    // The first setup kept its own.
    assert_ne!(job["setups"][0]["wcs"]["origin"], CORNER.to_value());

    // Without the preference a further setup starts from the current one's origin (M2m.15).
    let mut h = opened(None);
    Script::new(&mut h).click("Add setup");
    let current = h.state().job().unwrap()["setups"][0]["wcs"]["origin"].clone();
    let kind = match &current {
        Value::String(s) => s.clone(),
        v => v
            .as_object()
            .and_then(|o| o.keys().next().cloned())
            .unwrap_or_default(),
    };
    assert_eq!(
        setup_form(&h)
            .values
            .get("/wcs/origin#")
            .map(String::as_str),
        Some(kind.as_str())
    );
}

/// *Fit to part*'s margin starts with the preference, in the display units; 0 without it.
#[test]
fn the_fit_margin_starts_from_the_preferences() {
    for (prefs, label, expect) in [
        (None, "Fit margin (mm)", "0"),
        (
            Some(with(|p| p.fit_margin = Some(3.0))),
            "Fit margin (mm)",
            "3",
        ),
        (
            Some(with(|p| {
                p.fit_margin = Some(25.4);
                p.units = Units::Inch;
            })),
            "Fit margin (in)",
            "1",
        ),
    ] {
        let mut h = opened(prefs.as_deref());
        Script::new(&mut h).click("Add setup");
        assert_eq!(
            h.get_by_label(label).value().as_deref(),
            Some(expect),
            "{label}"
        );
        // Fit to part takes it: the part's box (60 × 40 at least) plus twice the margin.
        Script::new(&mut h).click(crate::form::FIT_TO_PART);
        // The margin reads (the stock's own checks are the stock editor's tests).
        let form = setup_form(&h);
        assert!(
            !form.errors.keys().any(|k| k.ends_with("/margin")),
            "{:?}",
            form.errors
        );
    }
}

/// The last job opens at start when the preferences ask for it; nothing opens without it,
/// without a recent job, or when the file is gone (the open's error, the start screen stays).
#[test]
fn the_last_job_opens_at_start() {
    let on = with(|p| p.open_last = true);
    let h = shell(Some(&on), Some(JOB));
    let opens = |h: &Harness<'_, Shell>| {
        h.state()
            .log()
            .iter()
            .filter(|r| r.id == "job.open")
            .count()
    };
    assert_eq!(opens(&h), 1);
    assert!(h.state().job().is_some(), "{:?}", h.state().problem_lines());

    let h = shell(None, Some(JOB));
    assert_eq!(opens(&h), 0);
    assert!(h.state().job().is_none());

    let h = shell(Some(&on), None);
    assert_eq!(opens(&h), 0);
    assert!(h.state().job().is_none());

    let h = shell(Some(&on), Some(crate::abs!("/w/gone.json")));
    assert_eq!(opens(&h), 1);
    assert!(h.state().job().is_none());
    assert!(!h.state().problem_lines().is_empty());

    // A job named on the command line goes first: only it opens.
    let h = shell_args(
        Some(&on),
        Some(crate::abs!("/w/gone.json")),
        vec![Ok(JOB.to_owned())],
    );
    let paths: Vec<Value> = h
        .state()
        .log()
        .iter()
        .filter(|r| r.id == "job.open")
        .map(|r| r.params["path"].clone())
        .collect();
    assert_eq!(paths, [json!(JOB)]);
    assert!(h.state().job().is_some());
}

/// The dialog's new controls: the origin's choice, the margin in the dialog's units and the
/// check box, applied and stored.
#[test]
fn the_dialog_sets_the_new_job_defaults() {
    let mut h = shell(None, None);
    let mut s = Script::new(&mut h);
    s.click(PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::NewJobs,
    ));
    s.choose(ORIGIN, &OriginPref::TopCenter.text());
    s.type_into(&format!("{FIT_MARGIN} (mm)"), "-2");
    assert!(s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.type_into(&format!("{FIT_MARGIN} (mm)"), "4");
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::General,
    ));
    s.click(OPEN_LAST);
    s.click(APPLY);
    let p = s.shell().prefs();
    assert_eq!(
        (p.origin, p.fit_margin, p.open_last),
        (Some(OriginPref::TopCenter), Some(4.0), true)
    );
}

/// M2i.10's recovery offer comes first (the lead's review of #593): the last job does not open
/// while an offer is open, nor after *Recover*; after *Discard* (or *Later*) it opens. A file
/// named on the command line still goes before it.
#[test]
fn the_recovery_offer_comes_before_the_last_job() {
    use crate::autosave::DISCARD;
    use crate::autosave::LATER;
    use crate::autosave::RECOVER;
    use crate::autosave::Snapshot;
    let on = with(|p| p.open_last = true);
    let mut job: Value = serde_json::from_slice(POCKET_JOB).expect("job");
    job["meta"]["name"] = json!("recovered");
    let left = Snapshot {
        job,
        path: Some(JOB.to_owned()),
    }
    .to_bytes(1_799_999_000)
    .expect("bytes");
    let left = [("session-0.json", left)];
    let opened = |h: &Harness<'_, Shell>| -> Vec<Value> {
        h.state()
            .log()
            .iter()
            .filter(|r| r.id == "job.open")
            .map(|r| r.params["path"].clone())
            .collect()
    };
    let name = |h: &Harness<'_, Shell>| h.state().job().map(|j| j["meta"]["name"].clone());

    // While the offer is open, nothing opens.
    let mut h = shell_left(Some(&on), Some(JOB), Vec::new(), &left);
    assert!(h.state().recovery_offer().is_some());
    h.run();
    assert!(opened(&h).is_empty());
    // Recover: only the recovered job opens.
    Script::new(&mut h).click(RECOVER);
    h.run();
    assert_eq!(opened(&h).len(), 1, "{:?}", opened(&h));
    assert_eq!(name(&h), Some(json!("recovered")));

    // Discard, or Later: the last job opens then.
    for answer in [DISCARD, LATER] {
        let mut h = shell_left(Some(&on), Some(JOB), Vec::new(), &left);
        assert!(opened(&h).is_empty());
        Script::new(&mut h).click(answer);
        h.run();
        assert_eq!(opened(&h), [json!(JOB)], "{answer}");
        assert_eq!(name(&h), Some(json!("07-pocket-rect")), "{answer}");
    }

    // A file on the command line waits for the offer too, then goes before the last job.
    let mut h = shell_left(
        Some(&on),
        Some(crate::abs!("/w/gone.json")),
        vec![Ok(JOB.to_owned())],
        &left,
    );
    assert!(opened(&h).is_empty());
    Script::new(&mut h).click(DISCARD);
    h.run();
    assert_eq!(opened(&h), [json!(JOB)]);
}
