//! M2i.11: the defaults of new operations (D120).

use super::*;
use crate::Selection;
use crate::Shell;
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
use crate::prefs::PREFS_NAME;
use crate::prefs::PREFS_SCHEMA;
use crate::prefs::Prefs;

const JOB: &str = crate::abs!("/w/job.json");

/// Corpus jobs with every kind of operation whose fields the defaults fill: a profile, a
/// pocket, a drill grid, Z-level roughing, waterline and raster finishing, adaptive clearing.
const CORPUS: [(&str, &[u8], &str, &[u8]); 5] = [
    (
        "06",
        include_bytes!("../../../../../corpus/06-profile-plate/job.json"),
        "part.dxf",
        include_bytes!("../../../../../corpus/06-profile-plate/part.dxf"),
    ),
    (
        "07",
        include_bytes!("../../../../../corpus/07-pocket-rect/job.json"),
        "part.dxf",
        include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf"),
    ),
    (
        "09",
        include_bytes!("../../../../../corpus/09-drill-grid/job.json"),
        "part.dxf",
        include_bytes!("../../../../../corpus/09-drill-grid/part.dxf"),
    ),
    (
        "17",
        include_bytes!("../../../../../corpus/17-hemisphere-r25/job.json"),
        "part.stl",
        include_bytes!("../../../../../corpus/17-hemisphere-r25/part.stl"),
    ),
    (
        "23",
        include_bytes!("../../../../../corpus/23-adaptive-open/job.json"),
        "part.dxf",
        include_bytes!("../../../../../corpus/23-adaptive-open/part.dxf"),
    ),
];

/// Every default set, each to a value no operation of the corpus has.
fn every_default() -> OpDefaults {
    OpDefaults {
        retract: Some(RetractPref::Full),
        entry: None,
        lead_in: Some(LeadPref::Arc(1.5)),
        lead_out: Some(LeadPref::Line(2.0)),
        allowance_xy: Some(0.2),
        allowance_z: Some(0.1),
        stepover: Some(0.3),
    }
}

fn stored(d: OpDefaults) -> Vec<u8> {
    Prefs {
        new_op: d,
        ..Prefs::default()
    }
    .to_bytes()
}

/// The shell over corpus job `n` at [`JOB`], with `prefs` stored as the preferences, the job
/// open.
fn shell_over(n: usize, prefs: Option<&[u8]>) -> Harness<'static, Shell> {
    let (_, job, part, bytes) = CORPUS[n];
    let files = SharedHost::with(&[
        (JOB, job),
        (&format!("{}/w/{part}", crate::harness::DRIVE), bytes),
    ]);
    let settings = MemSettings::over(&files);
    if let Some(p) = prefs {
        settings
            .store
            .borrow_mut()
            .insert(PREFS_NAME.into(), p.to_vec());
    }
    let engine = EngineDispatch::over(Box::new(files), library());
    let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings));
    let mut h = harness_sized(shell, TALL);
    h.run();
    let r = h
        .state_mut()
        .call("job.open", json!({ "path": JOB, "discard": true }));
    assert!(r.is_ok(), "{r:?}");
    h.state_mut().refresh();
    h.run();
    h
}

/// The new operation's form, once its editor is open.
fn new_op_form<'a>(h: &'a Harness<'_, Shell>) -> &'a Form {
    h.state()
        .ws
        .forms
        .get("new-op")
        .expect("the new operation's editor")
}

fn open_new(h: &mut Harness<'static, Shell>, button: &str) {
    let mut s = Script::new(h);
    s.click("Toolpaths");
    s.click(button);
}

#[test]
fn the_defaults_round_trip_and_are_left_out_when_unset() {
    let d = every_default();
    let p = Prefs {
        new_op: d,
        ..Prefs::default()
    };
    let bytes = p.to_bytes();
    assert_eq!(Prefs::parse(&bytes), (p, Vec::new()));
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        v["new_operation"],
        json!({
            "retract": "full",
            "lead_in": { "arc": { "r": 1.5 } },
            "lead_out": { "line": { "length": 2.0 } },
            "allowance_xy": 0.2,
            "allowance_z": 0.1,
            "stepover": 0.3,
        })
    );
    // Unset: no key, as the files written before M2i.11.
    let v: Value = serde_json::from_slice(&Prefs::default().to_bytes()).unwrap();
    assert!(v.get("new_operation").is_none(), "{v}");
    // Keep down reads back.
    let keep = OpDefaults {
        retract: Some(RetractPref::KeepDown),
        ..OpDefaults::default()
    };
    assert_eq!(Prefs::parse(&stored(keep)).0.new_op, keep);
}

/// Each value that is not what its member holds is a problem naming it, that default unset;
/// the others are read; an unknown member is ignored; nothing panics.
#[test]
fn a_bad_default_is_a_problem_and_left_unset() {
    let bad = [
        ("retract", json!("minimum")),
        ("retract", json!(3)),
        ("lead_in", json!({ "arc": { "r": 0 } })),
        ("lead_in", json!({ "arc": { "length": 2 } })),
        ("lead_in", json!({ "spiral": { "r": 2 } })),
        ("lead_out", json!({ "line": { "length": -1 } })),
        ("lead_out", json!({ "line": { "length": 1e9 } })),
        (
            "lead_out",
            json!({ "arc": { "r": 1 }, "line": { "length": 1 } }),
        ),
        ("lead_out", json!("arc")),
        ("allowance_xy", json!(-0.1)),
        ("allowance_z", json!("0.1")),
        ("stepover", json!(0)),
        ("stepover", json!(1.5)),
    ];
    for (key, x) in bad {
        let mut o = every_default().to_value();
        o[key] = x.clone();
        o["later"] = json!(true);
        let file = json!({ "schema": PREFS_SCHEMA, "new_operation": o });
        let (p, problems) = Prefs::parse(file.to_string().as_bytes());
        assert_eq!(problems.len(), 1, "{key} {x}: {problems:?}");
        assert!(
            problems[0].contains("of a new operation is")
                && problems[0].ends_with("a new operation starts with its own"),
            "{}",
            problems[0]
        );
        let mut expect = every_default().to_value();
        if let Some(o) = expect.as_object_mut() {
            o.remove(key);
        }
        assert_eq!(p.new_op.to_value(), expect, "{key} {x}");
    }
    // Not an object: one problem, no defaults.
    let file = json!({ "schema": PREFS_SCHEMA, "new_operation": [1] });
    let (p, problems) = Prefs::parse(file.to_string().as_bytes());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(p.new_op.is_empty());
}

/// The dialog's fields read in its units: a length typed in inches is kept in mm, a lead
/// without its size and a stepover above 1 cannot be applied, and a change of the units shows
/// the same lengths in the new ones.
#[test]
fn the_dialog_reads_the_defaults_in_its_units() {
    let mut d = OpDraft {
        retract: "keep_down".into(),
        lead_in: "arc".into(),
        lead_in_size: "0.1".into(),
        allowance_xy: "0.01".into(),
        stepover: "0.45".into(),
        ..OpDraft::default()
    };
    let read = d.read(Units::Inch).expect("reads");
    assert_eq!(read.retract, Some(RetractPref::KeepDown));
    assert_eq!(read.lead_in, Some(LeadPref::Arc(0.1 * 25.4)));
    assert_eq!(read.allowance_xy, Some(0.01 * 25.4));
    assert_eq!(read.stepover, Some(0.45));
    assert_eq!((read.lead_out, read.allowance_z), (None, None));
    d.convert(Units::Inch, Units::Mm);
    assert_eq!(
        (d.lead_in_size.as_str(), d.allowance_xy.as_str()),
        ("2.54", "0.254")
    );
    assert_eq!(d.read(Units::Mm), Ok(read));
    assert_eq!(OpDraft::of(&read, Units::Mm), d);

    let no_size = OpDraft {
        lead_out: "line".into(),
        ..OpDraft::default()
    };
    assert_eq!(
        no_size.read(Units::Mm),
        Err("The default lead-out needs its size".to_owned())
    );
    for (text, why) in [
        ("1.5", "at most 1"),
        ("x", "not a number"),
        ("0", "above 0"),
    ] {
        let d = OpDraft {
            stepover: text.into(),
            ..OpDraft::default()
        };
        let e = d.read(Units::Mm).expect_err(text);
        assert!(e.contains(why), "{text}: {e}");
    }
    let d = OpDraft {
        allowance_z: "-1".into(),
        ..OpDraft::default()
    };
    assert!(d.read(Units::Mm).is_err());
}

/// A new pocket starts from every default its form has a field for, each field saying where
/// its value came from; *Add the operation* writes them into the job.
#[test]
fn a_new_pocket_starts_from_the_preferences() {
    let mut h = shell_over(1, Some(&stored(every_default())));
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
    open_new(&mut h, "Add pocket");
    let form = new_op_form(&h);
    let value = |k: &str| form.values.get(k).cloned().unwrap_or_default();
    assert_eq!(value("/linking/retract"), "full");
    assert_eq!(value("/linking/lead_in#"), "arc");
    assert_eq!(value("/linking/lead_in/arc/r"), "1.5");
    assert_eq!(value("/linking/lead_out#"), "line");
    assert_eq!(value("/linking/lead_out/line/length"), "2");
    assert_eq!(value("/heights/allowance_xy"), "0.2");
    assert_eq!(value("/heights/allowance_z"), "0.1");
    // flat6 has no feed preset: the stepover is the preference's.
    assert_eq!(value("/kind/pocket/stepover"), "0.3");
    for key in [
        "/linking/retract",
        "/linking/lead_in/arc/r",
        "/linking/lead_out/line/length",
        "/heights/allowance_xy",
        "/heights/allowance_z",
        "/kind/pocket/stepover",
    ] {
        assert_eq!(
            form.sources.get(key).map(|(_, s)| s.as_str()),
            Some(SOURCE),
            "{key}: {:?}",
            form.sources
        );
    }
    // Starting values, not edits.
    assert!(!form.changed());
    assert!(
        h.get_all_by_label_contains(SOURCE).count() >= 1,
        "the line under the stepover"
    );

    let mut s = Script::new(&mut h);
    s.type_into("Bottom (mm)", "-2");
    for (label, v) in [
        ("Spindle (rpm)", "10000"),
        ("Cut feed (mm/min)", "800"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        s.type_into(label, v);
    }
    s.click("Add the operation");
    let job = h.state().job().expect("job").clone();
    let ops = job["setups"][0]["operations"].as_array().expect("ops");
    let op = ops.last().expect("added");
    assert_eq!(ops.len(), 2, "{:?}", h.state().problem_lines());
    // The helix a new pocket starts with (D164): the 6 mm tool's at 3°, r 1.5.
    assert_eq!(
        op["linking"],
        json!({
            "entry": { "helix": { "r": 1.5, "angle": 3.0, "or_plunge": true } },
            "lead_in": { "arc": { "r": 1.5 } },
            "lead_out": { "line": { "length": 2.0 } },
            "retract": "full",
        }),
        "{op}"
    );
    assert_eq!(op["heights"]["allowance_xy"], json!(0.2));
    assert_eq!(op["heights"]["allowance_z"], json!(0.1));
    assert_eq!(op["kind"]["pocket"]["stepover"], json!(0.3));
}

/// A default goes only where the kind's form has its field: a drill takes no retract, leads
/// or allowance; a facing no leads and no wall allowance; a raster's stepover is the share
/// times its tool's diameter, in mm.
#[test]
fn a_default_goes_only_where_the_operation_has_the_field() {
    let mut h = shell_over(2, Some(&stored(every_default())));
    open_new(&mut h, "Add drill");
    let form = new_op_form(&h);
    for key in [
        "/linking/retract",
        "/linking/lead_in#",
        "/heights/allowance_xy",
        "/heights/allowance_z",
    ] {
        let v = form.values.get(key).cloned().unwrap_or_default();
        assert!(v.is_empty() || v == "full", "{key}: {v}");
        assert!(!form.sources.contains_key(key), "{key}");
    }
    assert!(form.source.pointer("/linking/retract").is_none());

    let mut h = shell_over(1, Some(&stored(every_default())));
    open_new(&mut h, "Add facing");
    let form = new_op_form(&h);
    assert_eq!(form.source.pointer("/linking/lead_in"), None);
    assert_eq!(form.source.pointer("/heights/allowance_xy"), None);
    assert_eq!(
        form.values.get("/kind/facing/stepover").map(String::as_str),
        Some("0.3")
    );

    // The hemisphere's tool: a 6 mm ball; 0.3 × 6 mm.
    let mut h = shell_over(3, Some(&stored(every_default())));
    open_new(&mut h, "Add raster finishing");
    let form = new_op_form(&h);
    let d = h.state().job().expect("job")["tools"][0]["tool"]["cutter"]["d"]
        .as_f64()
        .expect("d");
    assert_eq!(
        form.values.get("/kind/dropcutter/stepover").cloned(),
        Some(crate::status_bar::mm(0.3 * d))
    );
    assert_eq!(
        form.values.get("/linking/retract").map(String::as_str),
        Some("full")
    );
    assert_eq!(
        form.values.get("/heights/allowance_z").map(String::as_str),
        Some("0.1")
    );
}

/// Without defaults a new operation starts as before: the raster keeps down, a pocket's
/// stepover is empty (its default), nothing says "from your preferences".
#[test]
fn without_defaults_a_new_operation_starts_as_before() {
    let mut h = shell_over(3, None);
    open_new(&mut h, "Add raster finishing");
    let form = new_op_form(&h);
    assert_eq!(
        form.values.get("/linking/retract").map(String::as_str),
        Some("keep_down")
    );
    assert!(form.sources.values().all(|(_, s)| s != SOURCE));
    let mut h = shell_over(1, None);
    open_new(&mut h, "Add pocket");
    let form = new_op_form(&h);
    assert_eq!(
        form.values.get("/kind/pocket/stepover").map(String::as_str),
        Some("")
    );
    assert_eq!(h.query_all_by_label_contains(SOURCE).count(), 0);
}

/// A tool's feed preset for the stock's material goes before the preference's stepover; the
/// preference fills what the preset leaves.
#[test]
fn a_feed_preset_goes_before_the_preference() {
    let d = OpDefaults {
        stepover: Some(0.3),
        ..OpDefaults::default()
    };
    let job = json!({
        "tools": [{ "id": "flat6", "tool": { "cutter": { "kind": "flat", "d": 6 } },
                    "presets": [{ "rpm": 9000, "cut": 900, "plunge": 300, "step_over": 3 }] }],
        "setups": [{ "stock": { "material": "aluminium" } }]
    });
    let fields = vec![crate::form::Field::num(
        "Stepover (× Ø)",
        "/kind/pocket/stepover",
    )];
    let mut form = Form::load(&fields, &json!({ "tool": "flat6" }));
    form.values.insert("/tool".into(), "flat6".into());
    let prefs = |_: &str| d.stepover_for("pocket", Some(6.0));
    let out = crate::editors::follow_tool(&mut form, &job, &[], 0, "pocket", &prefs);
    assert_eq!(
        out.values.get("/kind/pocket/stepover").map(String::as_str),
        Some("0.5")
    );
    assert!(out.from_prefs.is_empty());
    // Without the preset's stepover, the preference's.
    let mut job = job;
    job["tools"][0]["presets"][0]
        .as_object_mut()
        .map(|o| o.remove("step_over"));
    let mut form = Form::load(&fields, &json!({ "tool": "flat6" }));
    form.values.insert("/tool".into(), "flat6".into());
    let out = crate::editors::follow_tool(&mut form, &job, &[], 0, "pocket", &prefs);
    assert_eq!(
        out.values.get("/kind/pocket/stepover").map(String::as_str),
        Some("0.3")
    );
    assert_eq!(
        form.sources
            .get("/kind/pocket/stepover")
            .map(|(_, s)| s.as_str()),
        Some(SOURCE)
    );
}

/// D120: the preferences never change a program. Every corpus job here gives the same
/// `job.run` result, and stays the same job, under every default of new operations, with each
/// of its operations' editors opened, as without them.
#[test]
fn preferences_never_change_a_program() {
    // Not the hemisphere: its 3D operations take long to calculate, and they are no other
    // case for D120 than the others' (no existing operation's editor reads the defaults).
    for (n, (name, ..)) in CORPUS.iter().enumerate().filter(|(_, c)| c.0 != "17") {
        let run = |h: &mut Harness<'static, Shell>| {
            h.state_mut()
                .call("job.run", json!({ "session": true }))
                .unwrap_or_else(|e| panic!("{name}: {e:?}"))
        };
        let mut plain = shell_over(n, None);
        let before = plain.state().job().cloned();
        let expect = run(&mut plain);

        let mut h = shell_over(n, Some(&stored(every_default())));
        let ops: Vec<String> = before.as_ref().expect("job")["setups"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|s| s["operations"].as_array().cloned().unwrap_or_default())
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        assert!(!ops.is_empty(), "{name}");
        for op in ops {
            h.state_mut().select(Selection::Op(op));
            h.run();
        }
        assert_eq!(h.state().job().cloned(), before, "{name}: the job changed");
        assert_eq!(run(&mut h), expect, "{name}: the program changed");
    }
}

/// The dialog's *New operations* group: the choices and lengths applied and stored, a lead's
/// size asked for once a lead is chosen, a stepover above 1 not applied.
#[test]
fn the_dialog_sets_the_defaults() {
    use crate::prefs::APPLY;
    use crate::prefs::PREFERENCES;
    let mut h = shell_over(1, None);
    let mut s = Script::new(&mut h);
    s.click(PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::NewJobs,
    ));
    s.choose(RETRACT, "Keep down");
    assert!(
        s.h.query_by_label(&format!("{LEAD_IN_SIZE} (mm)"))
            .is_none()
    );
    s.choose(LEAD_IN, "Arc");
    s.type_into(&format!("{LEAD_IN_SIZE} (mm)"), "1.2");
    s.type_into(&format!("{ALLOWANCE_XY} (mm)"), "0.3");
    s.type_into(STEPOVER, "1.5");
    assert!(s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.type_into(STEPOVER, "0.35");
    assert!(!s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.click(APPLY);
    assert_eq!(
        s.shell().prefs().new_op,
        OpDefaults {
            retract: Some(RetractPref::KeepDown),
            lead_in: Some(LeadPref::Arc(1.2)),
            allowance_xy: Some(0.3),
            stepover: Some(0.35),
            ..OpDefaults::default()
        }
    );
}

/// M2l.18: the default entry round-trips in the job format's encoding; an entry the format
/// would refuse is a problem and left unset.
#[test]
fn the_default_entry_round_trips_and_a_bad_one_is_a_problem() {
    for (entry, v) in [
        (EntryPref::Plunge, json!("plunge")),
        (
            EntryPref::Ramp { angle: 4.0 },
            json!({ "ramp": { "angle": 4.0 } }),
        ),
        (
            EntryPref::Helix { r: 1.5, angle: 2.5 },
            json!({ "helix": { "r": 1.5, "angle": 2.5 } }),
        ),
    ] {
        let d = OpDefaults {
            entry: Some(entry),
            ..OpDefaults::default()
        };
        let bytes = stored(d);
        assert_eq!(
            Prefs::parse(&bytes),
            (
                Prefs {
                    new_op: d,
                    ..Prefs::default()
                },
                Vec::new()
            )
        );
        let file: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(file["new_operation"]["entry"], v);
    }
    for x in [
        json!("helix"),
        json!({ "ramp": { "angle": 0 } }),
        json!({ "ramp": { "angle": 91 } }),
        json!({ "ramp": { "angle": 3, "r": 1 } }),
        json!({ "helix": { "angle": 3 } }),
        json!({ "helix": { "r": -1, "angle": 3 } }),
        json!({ "spiral": { "angle": 3 } }),
        json!(7),
    ] {
        let file = json!({ "schema": PREFS_SCHEMA, "new_operation": { "entry": x } });
        let (p, problems) = Prefs::parse(file.to_string().as_bytes());
        assert_eq!(problems.len(), 1, "{x}: {problems:?}");
        assert!(problems[0].contains("default entry"), "{}", problems[0]);
        assert_eq!(p.new_op.entry, None, "{x}");
    }
}

/// M2l.18: the dialog's entry reads its angle in degrees and its radius in the dialog's units,
/// and asks for what a ramp or a helix needs.
#[test]
fn the_dialog_reads_the_default_entry() {
    let mut d = OpDraft {
        entry: "helix".into(),
        entry_angle: "2.5".into(),
        entry_r: "0.05".into(),
        ..OpDraft::default()
    };
    let read = d.read(Units::Inch).expect("reads");
    assert_eq!(
        read.entry,
        Some(EntryPref::Helix {
            r: 0.05 * 25.4,
            angle: 2.5
        })
    );
    d.convert(Units::Inch, Units::Mm);
    assert_eq!(
        (d.entry_r.as_str(), d.entry_angle.as_str()),
        ("1.27", "2.5")
    );
    assert_eq!(OpDraft::of(&read, Units::Mm), d);
    for (entry, angle, r, why) in [
        ("ramp", "", "", "needs its angle"),
        ("ramp", "95", "", "at most 90"),
        ("helix", "3", "", "needs its radius"),
        ("helix", "3", "0", "above 0"),
    ] {
        let d = OpDraft {
            entry: entry.into(),
            entry_angle: angle.into(),
            entry_r: r.into(),
            ..OpDraft::default()
        };
        let e = d.read(Units::Mm).expect_err(entry);
        assert!(e.contains(why), "{entry} {angle} {r}: {e}");
    }
    let plunge = OpDraft {
        entry: "plunge".into(),
        ..OpDraft::default()
    };
    assert_eq!(
        plunge.read(Units::Mm).unwrap().entry,
        Some(EntryPref::Plunge)
    );
}

/// M2l.18: a new pocket starts with the default entry, which *Add the operation* writes into
/// the job; adaptive clearing, which makes its own entries (D71), has no entry field and keeps
/// them.
#[test]
fn a_new_operation_starts_with_the_default_entry_where_it_takes_one() {
    let helix = OpDefaults {
        entry: Some(EntryPref::Helix { r: 1.5, angle: 2.5 }),
        ..OpDefaults::default()
    };
    let mut h = shell_over(1, Some(&stored(helix)));
    open_new(&mut h, "Add pocket");
    let form = new_op_form(&h);
    let value = |k: &str| form.values.get(k).cloned().unwrap_or_default();
    assert_eq!(value("/linking/entry#"), "helix");
    assert_eq!(value("/linking/entry/helix/r"), "1.5");
    assert_eq!(value("/linking/entry/helix/angle"), "2.5");
    for key in ["/linking/entry/helix/r", "/linking/entry/helix/angle"] {
        assert_eq!(
            form.sources.get(key).map(|(_, s)| s.as_str()),
            Some(SOURCE),
            "{key}: {:?}",
            form.sources
        );
    }
    assert!(!form.changed());
    let mut s = Script::new(&mut h);
    s.type_into("Bottom (mm)", "-2");
    for (label, v) in [
        ("Spindle (rpm)", "10000"),
        ("Cut feed (mm/min)", "800"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        s.type_into(label, v);
    }
    s.click("Add the operation");
    let job = h.state().job().expect("job").clone();
    let op = job["setups"][0]["operations"]
        .as_array()
        .and_then(|o| o.last())
        .expect("added")
        .clone();
    assert_eq!(
        op["linking"]["entry"],
        json!({ "helix": { "r": 1.5, "angle": 2.5 } }),
        "{op} {:?}",
        h.state().problem_lines()
    );

    let mut h = shell_over(4, Some(&stored(helix)));
    open_new(&mut h, "Add adaptive clearing");
    let form = new_op_form(&h);
    assert_eq!(
        form.source.pointer("/linking/entry"),
        None,
        "{}",
        form.source
    );
    assert!(!form.sources.contains_key("/linking/entry/helix/r"));
}

/// M2l.18: the dialog's *Default entry* asks for the angle of a ramp and a helix and the
/// radius of a helix, and stores what it reads.
#[test]
fn the_dialog_sets_the_default_entry() {
    use crate::prefs::APPLY;
    use crate::prefs::PREFERENCES;
    let mut h = shell_over(1, None);
    let mut s = Script::new(&mut h);
    s.click(PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::NewJobs,
    ));
    let angle = format!("{ENTRY_ANGLE} (deg)");
    let radius = format!("{ENTRY_RADIUS} (mm)");
    assert!(s.h.query_by_label(&angle).is_none());
    s.choose(ENTRY, "Ramp");
    assert!(s.h.query_by_label(&radius).is_none());
    s.choose(ENTRY, "Helix");
    s.type_into(&angle, "2.5");
    assert!(s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.type_into(&radius, "1.5");
    assert!(!s.h.get_by_label(APPLY).accesskit_node().is_disabled());
    s.click(APPLY);
    assert_eq!(
        s.shell().prefs().new_op.entry,
        Some(EntryPref::Helix { r: 1.5, angle: 2.5 })
    );
}

/// M2l.18 (D155, D164): the form shows the helix `op.add` would write (the engine's values,
/// `pathcraft_engine::new_op`): a pocket's and a plain roughing's, none for the other kinds or a
/// tool that may not ramp.
#[test]
fn the_default_helix_follows_the_tool() {
    let tool = |extra: Value| {
        let mut t = json!({ "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6.0 },
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true } });
        if let (Some(o), Some(e)) = (t["tool"].as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        t
    };
    let texts = |kind: &str, t: Value| default_helix_texts(kind, Some(&t));
    let six = texts("pocket", tool(json!({})));
    assert_eq!(
        six.get("/linking/entry#").map(String::as_str),
        Some("helix")
    );
    assert_eq!(
        six.get("/linking/entry/helix/r").map(String::as_str),
        Some("1.5")
    );
    assert_eq!(
        six.get("/linking/entry/helix/angle").map(String::as_str),
        Some("3")
    );
    assert_eq!(
        six.get("/linking/entry/helix/or_plunge")
            .map(String::as_str),
        Some("true")
    );
    let two = texts("zlevel", tool(json!({ "max_ramp_angle": 2.0 })));
    assert_eq!(
        two.get("/linking/entry/helix/angle").map(String::as_str),
        Some("2")
    );
    for kind in ["profile", "adaptive", "facing", "engrave", "drill"] {
        assert!(texts(kind, tool(json!({}))).is_empty(), "{kind}");
    }
    assert!(texts("pocket", tool(json!({ "center_cutting": false }))).is_empty());
    assert!(default_helix_texts("pocket", None).is_empty());
}

/// M2l.18: a new Z-level roughing starts with the helix, saying where it came from; the entry
/// of an operation already in the job stays as the job has it; a preference's entry goes
/// before the helix.
#[test]
fn a_new_roughing_starts_with_the_helix_and_a_job_keeps_its_entry() {
    let mut h = shell_over(3, None);
    open_new(&mut h, "Add Z-level roughing");
    let form = new_op_form(&h);
    let value = |k: &str| form.values.get(k).cloned().unwrap_or_default();
    assert_eq!(value("/linking/entry#"), "helix");
    // flat8: r 2 at 3°.
    assert_eq!(value("/linking/entry/helix/r"), "2");
    assert_eq!(value("/linking/entry/helix/angle"), "3");
    assert_eq!(
        form.sources
            .get("/linking/entry/helix/r")
            .map(|(_, s)| s.as_str()),
        Some(HELIX_SOURCE)
    );
    assert!(!form.changed());

    // The roughing already in the job: its entry (absent, a plunge) is kept.
    let before = h.state().job().cloned().unwrap();
    Script::new(&mut h).click("Operation rough");
    let form = &h.state().ws.forms["op:rough"];
    assert_ne!(
        form.values.get("/linking/entry#").map(String::as_str),
        Some("helix")
    );
    assert!(form.sources.values().all(|(_, s)| s != HELIX_SOURCE));
    assert!(!form.changed());
    assert_eq!(h.state().job().cloned().unwrap(), before);

    // The preferences' entry goes first.
    let ramp = OpDefaults {
        entry: Some(EntryPref::Ramp { angle: 4.0 }),
        ..OpDefaults::default()
    };
    let mut h = shell_over(1, Some(&stored(ramp)));
    open_new(&mut h, "Add pocket");
    let form = new_op_form(&h);
    assert_eq!(
        form.values.get("/linking/entry#").map(String::as_str),
        Some("ramp")
    );
    assert!(form.sources.values().all(|(_, s)| s != HELIX_SOURCE));
    // A profile keeps its plunge.
    let mut h = shell_over(0, None);
    open_new(&mut h, "Add profile");
    let form = new_op_form(&h);
    assert_ne!(
        form.values.get("/linking/entry#").map(String::as_str),
        Some("helix")
    );
}
