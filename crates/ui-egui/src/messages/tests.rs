//! The Messages tab (M2b.3): the rule of what clears a message, where messages point, the
//! explanations, and the tab, badge and toast in the headless harness.

use super::*;
use crate::LeftTab;
use crate::form::Field;
use crate::form::Form;
use crate::form::Kind;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use pathcraft_engine::explain::explain;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = "/w/plate.dxf";

fn push(m: &mut Messages, severity: Severity, code: &str) -> u64 {
    m.push(severity, code, "text", None, Some("job.edit"))
        .unwrap()
}

fn seqs(list: &[Message]) -> Vec<u64> {
    list.iter().map(|m| m.seq).collect()
}

/// The rule of the module: a new run of a scope replaces that scope's errors and warnings,
/// notes last one action, a new job retires everything but the start-up problems, Clear
/// retires everything, and nothing leaves without a trace.
#[test]
fn messages_stay_until_an_action_clears_them() {
    let mut m = Messages::default();
    m.begin(Scope::Start);
    let start = push(&mut m, Severity::Warning, code::START_UP);
    m.begin(Scope::Calc("top".into()));
    let calc = push(&mut m, Severity::Error, "verification_failed");
    m.begin(Scope::Edit("op:op-1".into()));
    let edit = push(&mut m, Severity::Error, "invalid_job");
    let edit_warning = push(&mut m, Severity::Warning, "invalid_value");
    m.begin(Scope::History);
    let note = push(&mut m, Severity::Info, "undone");
    assert_eq!(seqs(m.current()), [start, calc, edit, edit_warning, note]);
    assert_eq!(
        m.counts(),
        Counts {
            errors: 2,
            warnings: 2,
            info: 1
        }
    );

    // Another action: the note goes, the errors of other scopes stay.
    m.begin(Scope::Import);
    assert_eq!(seqs(m.current()), [start, calc, edit, edit_warning]);
    assert_eq!(seqs(m.earlier()), [note]);
    // The same editor applied again: its errors and warnings go.
    m.begin(Scope::Edit("op:op-1".into()));
    assert_eq!(seqs(m.current()), [start, calc]);
    // Another editor leaves the calculation's error alone; the setup's next calculation
    // replaces it.
    m.begin(Scope::Edit("op:op-2".into()));
    assert_eq!(seqs(m.current()), [start, calc]);
    m.begin(Scope::Calc("other".into()));
    assert_eq!(seqs(m.current()), [start, calc]);
    m.begin(Scope::Calc("top".into()));
    assert_eq!(seqs(m.current()), [start]);
    assert_eq!(seqs(m.earlier()), [calc, edit, edit_warning, note]);

    // A new job: the messages of earlier actions go, except the start-up problems; the
    // opening action's own stay.
    m.begin(Scope::Edit("tool:t1".into()));
    let tool = push(&mut m, Severity::Error, "invalid_value");
    m.begin(Scope::Job);
    let opened = push(&mut m, Severity::Warning, "part_changed");
    m.new_job();
    assert_eq!(seqs(m.current()), [start, opened]);
    assert!(m.earlier().iter().any(|x| x.seq == tool));

    // Clear: everything current goes to Earlier, in order.
    m.clear();
    assert!(m.current().is_empty());
    assert_eq!(m.counts(), Counts::default());
    let earlier = seqs(m.earlier());
    assert!(earlier.windows(2).all(|w| w[0] < w[1]), "{earlier:?}");
    assert_eq!(earlier.len(), 7);
    assert!(m.find(start).is_some());
}

/// Earlier keeps the last MAX_EARLIER messages and counts the rest; one action lists at most
/// MAX_PER_ACTION and counts what it had beyond them.
#[test]
fn nothing_is_dropped_without_a_count() {
    let mut m = Messages::default();
    m.begin(Scope::Import);
    for _ in 0..MAX_PER_ACTION + 5 {
        m.push(
            Severity::Warning,
            "import_warning",
            "w",
            None,
            Some("part.import"),
        );
    }
    assert_eq!(m.current().len(), MAX_PER_ACTION + 1);
    let last = m.current().last().unwrap();
    assert_eq!(last.code, code::MORE_MESSAGES);
    assert_eq!(last.text, "5 more messages of this action are not listed");
    // The next action lists again.
    m.begin(Scope::Import);
    assert!(
        m.push(Severity::Error, "import_failed", "e", None, None)
            .is_some()
    );

    let mut m = Messages::default();
    for i in 0..MAX_EARLIER + 3 {
        m.begin(Scope::Edit(format!("op:{i}")));
        m.push(Severity::Info, "no_change", "n", None, None);
    }
    m.clear();
    assert_eq!(m.earlier().len(), MAX_EARLIER);
    assert_eq!(m.trimmed(), 3);
    // The newest are kept.
    assert_eq!(
        m.earlier().last().map(|x| x.seq),
        Some(u64::try_from(MAX_EARLIER + 2).unwrap())
    );
}

/// A command's error lists every problem it carries under it; an error raises the toast, which
/// lasts TOAST_SECONDS from when it is first shown.
#[test]
fn errors_carry_their_problems_and_raise_a_toast() {
    let mut m = Messages::default();
    m.begin(Scope::Edit("setup:top".into()));
    let mut e = CommandError::new("invalid_job", "the edit is rejected");
    e.diagnostics.push(Diagnostic::new(
        Severity::Error,
        "invalid_value",
        "max below min",
        Some(Location::Job {
            pointer: "/setups/0/stock/shape/box/max".into(),
        }),
    ));
    m.error(&e, "job.edit");
    let [top, child] = m.current() else {
        panic!("{:?}", m.current());
    };
    assert_eq!(child.part_of, Some(top.seq));
    assert_eq!(top.command.as_deref(), Some("job.edit"));
    assert_eq!(
        child.line(),
        "invalid_value: max below min (at job /setups/0/stock/shape/box/max)"
    );
    let t = m.toast().unwrap();
    assert_eq!((t.seq, t.title.as_str()), (top.seq, "The job is not valid"));
    assert_eq!(m.tick_toast(10.0), Some(TOAST_SECONDS));
    assert!(m.tick_toast(10.0 + TOAST_SECONDS - 0.5).is_some());
    assert_eq!(m.tick_toast(10.0 + TOAST_SECONDS), None);
    assert!(m.toast().is_none());
    // Warnings and notes raise none; a diagnostic that does not decode is kept as text.
    m.diagnostics(
        &json!({ "diagnostics": [
            { "severity": "warning", "code": "unreachable", "message": "narrow" },
            "not a diagnostic",
        ] }),
        "job.edit",
    );
    assert!(m.toast().is_none());
    let codes: Vec<&str> = m.current().iter().map(|x| x.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            "invalid_job",
            "invalid_value",
            "unreachable",
            code::UNREADABLE_DIAGNOSTIC
        ]
    );
    // Hostile results are no panic.
    m.diagnostics(&json!(7), "x");
    m.diagnostics(&json!({ "diagnostics": "x" }), "x");
    assert_eq!(m.tick_toast(f64::NAN), None);
}

/// Pointers into the job name the editor of what they point into and the field in it.
#[test]
fn job_pointers_name_editors_and_fields() {
    let job = json!({
        "machine": { "ref": { "id": "m" } },
        "parts": [{ "id": "plate" }],
        "tools": [{ "id": "flat6" }],
        "setups": [{ "id": "top", "operations": [{ "id": "pocket" }] }],
    });
    let other = Scope::Job;
    let field = |editor: &str, pointer: &str| {
        Some(Target::Field {
            editor: editor.into(),
            pointer: pointer.into(),
        })
    };
    let t = |p: &str, s: &Scope| job_target(&job, p, s);
    assert_eq!(
        t("/setups/0/operations/0/heights/bottom", &other),
        field("op:pocket", "/heights/bottom")
    );
    assert_eq!(t("/setups/0/operations/0", &other), field("op:pocket", ""));
    assert_eq!(
        t("/setups/0/stock/shape/box/max", &other),
        field("setup:top", "/stock/shape/box/max")
    );
    assert_eq!(
        t("/parts/0/transform", &other),
        field("part:plate", "/transform")
    );
    assert_eq!(
        t("/tools/0/tool/cutter/r", &other),
        field("tool:flat6", "/tool/cutter/r")
    );
    assert_eq!(t("/machine", &other), Some(Target::Machine));
    // What the current job lacks is the new item of the editor the message came from.
    let new_op = Scope::Edit("new-op".into());
    assert_eq!(
        t("/setups/0/operations/1/feeds/cut", &new_op),
        field("new-op", "/feeds/cut")
    );
    assert_eq!(t("/setups/0/operations/1/feeds/cut", &other), None);
    let new_tool = Scope::Edit("new-tool".into());
    assert_eq!(
        t("/tools/1/tool/d", &new_tool),
        field("new-tool", "/tool/d")
    );
    let new_setup = Scope::Edit("new-setup".into());
    assert_eq!(t("/setups/1/id", &new_setup), field("new-setup", "/id"));
    assert_eq!(t("/parts/5", &other), None);
    // Not pointers, or not into anything an editor shows: no target, no panic.
    for p in [
        "",
        "setups",
        "/",
        "/meta/name",
        "/setups/x",
        "/setups/0/operations/y",
        "/tools/-",
    ] {
        assert_eq!(t(p, &new_tool), None, "{p}");
    }
}

/// A form finds the field a pointer of the engine names.
#[test]
fn forms_find_the_field_of_a_pointer() {
    let fields = vec![
        Field::num("Bottom (mm)", "/heights/bottom"),
        Field::new(
            "Stock min",
            "/stock/shape/box/min",
            Kind::Nums {
                n: 3,
                required: true,
            },
        ),
        Field::new(
            "Entry",
            "/linking/entry",
            Kind::Variant {
                absent: crate::form::Absent::First,
                variants: vec![
                    crate::form::Variant::unit("plunge"),
                    crate::form::Variant::with(
                        "helix",
                        vec![Field::req("Helix radius (mm)", "/r")],
                    ),
                ],
            },
        ),
    ];
    let mut form = Form::load(&fields, &json!({}));
    let key = |f: &Form, p: &str| f.field_key(p);
    assert_eq!(
        key(&form, "/heights/bottom").as_deref(),
        Some("/heights/bottom")
    );
    assert_eq!(
        key(&form, "/stock/shape/box/min").as_deref(),
        Some("/stock/shape/box/min/0")
    );
    assert_eq!(
        key(&form, "/stock/shape/box/min/2").as_deref(),
        Some("/stock/shape/box/min/2")
    );
    assert_eq!(
        key(&form, "/linking/entry").as_deref(),
        Some("/linking/entry#")
    );
    assert_eq!(
        key(&form, "/linking/entry/helix/r").as_deref(),
        Some("/linking/entry/helix/r")
    );
    // Deeper than any field: the closest field above.
    assert_eq!(
        key(&form, "/heights/bottom/extra").as_deref(),
        Some("/heights/bottom")
    );
    assert_eq!(key(&form, "/feeds/cut"), None);
    assert_eq!(key(&form, ""), None);
    assert!(form.locate("/heights/bottom", "invalid_value: below the stock"));
    assert_eq!(form.focus.as_deref(), Some("/heights/bottom"));
    assert_eq!(
        form.errors.get("/heights/bottom").map(String::as_str),
        Some("invalid_value: below the stock")
    );
    assert!(!form.locate("/nowhere", "x"));
}

/// The shell's own codes are all listed, each explained once, and none is an engine code.
#[test]
fn the_shells_codes_are_explained() {
    let source = include_str!("../messages.rs");
    let module = source
        .split("pub mod code {")
        .nth(1)
        .and_then(|s| s.split("pub const ALL").next())
        .unwrap();
    let defined: Vec<&str> = module
        .match_indices(": &str = \"")
        .map(|(at, m)| {
            let rest = &module[at + m.len()..];
            &rest[..rest.find('"').unwrap()]
        })
        .collect();
    assert_eq!(defined, code::ALL);
    let explained: Vec<&str> = UI_EXPLANATIONS.iter().map(|x| x.code).collect();
    assert_eq!(explained, code::ALL);
    for c in code::ALL {
        assert!(explain(c).is_none(), "{c} is an engine code too");
        let x = explanation(c).unwrap();
        assert!(x.meaning.ends_with('.') && x.action.ends_with('.'), "{c}");
        assert!(!x.title.is_empty() && !x.title.ends_with('.'), "{c}");
    }
    // The engine's codes come from the engine's table.
    assert_eq!(
        explanation("gouge").map(|x| x.title),
        Some("Gouge into the part")
    );
}

// --- In the shell ----------------------------------------------------------------------------

fn ui() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    harness_sized(shell_with(host), TALL)
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn current(h: &Harness<'_, Shell>, code: &str) -> Message {
    h.state()
        .messages()
        .current()
        .iter()
        .find(|m| m.code == code)
        .cloned()
        .unwrap_or_else(|| panic!("no {code}: {:?}", h.state().problem_lines()))
}

/// An error goes to the Messages tab with its explanation and what to do, the tab's badge
/// counts it, and a toast announces it until the tab is opened.
#[test]
fn an_error_is_explained_counted_and_announced() {
    let mut h = ui();
    assert!(h.query_by_label("Show messages").is_none());
    type_into(&mut h, "Job file", "/w/missing.pcjob.json");
    click(&mut h, "Open");
    let m = current(&h, "io");
    assert_eq!(m.scope, Scope::Job);
    assert_eq!(h.state().messages().counts().errors, 1);
    // The badge on the tab (drawn by the theme, not a widget of its own), and the toast over
    // the 3D view.
    assert_eq!(
        h.state().messages_badge(),
        Some(crate::theme::Badge {
            count: 1,
            severity: crate::theme::Severity::Error
        })
    );
    assert_eq!(
        h.state().messages_counts_text(),
        "1 errors, 0 warnings, 0 notes"
    );
    h.get_by_label("Error: File not readable or writable");
    // The toast opens the tab, which shows the message, its explanation and what to do.
    click(&mut h, "Show messages");
    assert_eq!(h.state().bottom_tab(), BottomTab::Messages);
    assert!(h.state().messages().toast().is_none());
    assert!(h.query_by_label("Show messages").is_none());
    h.get_by_label("File not readable or writable");
    h.get_by_label("· job file");
    h.get_by_label_contains("io: cannot read /w/missing.pcjob.json");
    let x = explain("io").unwrap();
    h.get_by_label(&format!("{} What to do: {}", x.meaning, x.action));
    // It points at nothing the app can show.
    assert!(h.get_by_label("Locate").accesskit_node().is_disabled());
    // The control channel's ui.state has it.
    let s = crate::control::ui_state(h.state_mut());
    assert_eq!(s["messages"]["counts"]["errors"], 1);
    assert_eq!(s["messages"]["current"][0]["code"], "io");
    assert_eq!(s["messages"]["current"][0]["title"], x.title);
    assert_eq!(s["messages"]["current"][0]["action"], x.action);
    assert_eq!(s["messages"]["current"][0]["locatable"], false);
    assert_eq!(s["messages"]["current"][0]["scope"], "job file");
}

/// A `parse` error at a command's params (here a `job.edit` patch whose part names the format
/// `stp`, as the shell's import once did) is explained as a malformed request, a PathCraft bug
/// from the app, not as a file to correct at a line and column.
#[test]
fn a_parse_error_in_params_is_explained_as_a_request() {
    let mut h = ui();
    click(&mut h, "Start a new job");
    let part = json!({
        "id": "p",
        "source": { "path": "/w/p.stp", "sha256": "0".repeat(64), "format": "stp" },
    });
    let shell = h.state_mut();
    shell.begin(Scope::Import);
    let r = shell.edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/parts/-", "value": part }] }),
    );
    assert!(r.is_none());
    h.run();
    click(&mut h, "Show messages");
    let m = current(&h, "parse");
    assert!(m.text.contains("unknown variant `stp`"), "{}", m.text);
    let x = m.explanation().unwrap();
    assert_eq!(x, &pathcraft_engine::explain::PARSE_IN_PARAMS);
    assert_ne!(Some(x), explain("parse"));
    h.get_by_label("Request not readable");
    h.get_by_label(&format!("{} What to do: {}", x.meaning, x.action));
    assert!(
        h.query_by_label_contains("at the line and column given")
            .is_none(),
        "the file explanation is shown"
    );
}

/// A toast goes by itself after a few seconds of the UI's clock.
#[test]
fn the_toast_goes_after_a_few_seconds() {
    let mut h = ui();
    type_into(&mut h, "Job file", "/w/missing.pcjob.json");
    click(&mut h, "Open");
    h.get_by_label("Show messages");
    // kittest's clock moves a quarter second per frame.
    h.run_steps(30);
    assert!(h.state().messages().toast().is_none());
    assert!(h.query_by_label("Show messages").is_none());
    // The message stays.
    assert_eq!(h.state().messages().counts().errors, 1);
}

/// Builds the corpus pocket job through the editors (as `harness::build_pocket_job`).
fn pocket(h: &mut Harness<'_, Shell>) {
    crate::harness::build_pocket_job(&mut Script::new(h), PART_PATH).unwrap();
}

/// Click-to-locate a field: a value the engine rejects opens its editor and focuses the field,
/// marked with the message; a field that does not read as a number does the same without a
/// command.
#[test]
fn locate_focuses_the_field_a_message_points_to() {
    let mut h = ui();
    pocket(&mut h);
    let before = h.state().job().cloned();
    // The engine rejects a negative step-down at the operation's field.
    type_into(&mut h, "Step down (mm)", "-2");
    click(&mut h, "Apply operation");
    assert_eq!(h.state().job().cloned(), before);
    let problem = h
        .state()
        .messages()
        .current()
        .iter()
        .find(|m| matches!(&m.location, Some(Location::Job { pointer }) if pointer.ends_with("/heights/step_down")))
        .cloned()
        .unwrap_or_else(|| panic!("{:?}", h.state().problem_lines()));
    assert_eq!(problem.scope, Scope::Edit("op:pocket".into()));
    assert_eq!(
        h.state().message_target(problem.seq),
        Some(Target::Field {
            editor: "op:pocket".into(),
            pointer: "/heights/step_down".into()
        })
    );
    // Another selection and tab; Locate brings the operation back and focuses the field.
    click(&mut h, "Setup");
    h.state_mut().ws.selection = Selection::None;
    h.run();
    click(&mut h, "Messages");
    let row = h
        .get_all_by_label("Locate")
        .find(|n| !n.accesskit_node().is_disabled())
        .unwrap();
    row.click();
    h.run();
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    assert_eq!(h.state().left_tab(), LeftTab::GeometryOps);
    assert!(h.get_by_label("Step down (mm)").is_focused());
    // The message in the tab, and beside the field.
    assert_eq!(h.get_all_by_label_contains(&problem.line()).count(), 2);

    // A field the form cannot read: the message points at it without a command.
    let n = h.state().log().len();
    type_into(&mut h, "Cut feed (mm/min)", "fast");
    click(&mut h, "Apply operation");
    assert_eq!(h.state().log().len(), n, "nothing is sent");
    let bad = current(&h, code::INVALID_FIELD);
    assert_eq!(bad.field, Some(("op:pocket".into(), "/feeds/cut".into())));
    // The new apply of the same editor replaced the engine's messages.
    assert!(h.state().messages().find(problem.seq).is_some());
    assert!(
        !h.state()
            .messages()
            .current()
            .iter()
            .any(|m| m.seq == problem.seq)
    );
    click(&mut h, "Bottom (mm)");
    assert!(h.state_mut().locate_message(bad.seq));
    h.run();
    assert!(h.get_by_label("Cut feed (mm/min)").is_focused());
}

/// Locate a part (a note of its import points to its file), the Verify tab (a failed
/// verification), a G-code line and a point in the 3D view.
#[test]
fn locate_shows_parts_findings_lines_and_points() {
    let mut h = ui();
    pocket(&mut h);
    let size = h
        .state()
        .messages()
        .earlier()
        .iter()
        .chain(h.state().messages().current())
        .find(|m| m.code == "bounding_box")
        .cloned()
        .unwrap();
    assert_eq!(size.severity, Severity::Info);
    h.state_mut().ws.selection = Selection::None;
    assert!(h.state_mut().locate_message(size.seq));
    assert_eq!(h.state().selection(), &Selection::Part("plate".into()));

    // A calculation that passes: the program is there for its lines; the view for points.
    click(&mut h, "Calculate all");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    h.state_mut().begin(Scope::Calc("top".into()));
    let line = h
        .state_mut()
        .msgs
        .push(
            Severity::Warning,
            "gcode_warning",
            "w",
            Some(Location::GcodeLine { line: 3 }),
            Some("job.run"),
        )
        .unwrap();
    let point = h
        .state_mut()
        .msgs
        .push(
            Severity::Warning,
            "unreachable",
            "w",
            Some(Location::Point {
                at: [40.0, 30.0, -2.0],
            }),
            Some("job.run"),
        )
        .unwrap();
    assert!(h.state_mut().locate_message(line));
    assert_eq!(h.state().bottom_tab(), BottomTab::Gcode);
    assert_eq!(h.state().gcode_line(), (0, Some(3)));
    assert!(h.state_mut().locate_message(point));
    assert_eq!(h.state().view().marker(), Some([40.0, 30.0, -2.0]));

    // A calculation the engine refuses points into the job: the operation's field.
    h.state_mut().ws.selection = Selection::Op("pocket".into());
    h.run();
    type_into(&mut h, "Bottom (mm)", "-40");
    click(&mut h, "Apply operation");
    click(&mut h, "Calculate all");
    let failed = current(&h, "invalid_value");
    assert_eq!(failed.scope, Scope::Calc("top".into()));
    assert_eq!(
        h.state().message_target(failed.seq),
        Some(Target::Field {
            editor: "op:pocket".into(),
            pointer: "/heights/bottom".into()
        })
    );
    h.state_mut().ws.selection = Selection::None;
    assert!(h.state_mut().locate_message(failed.seq));
    h.run();
    assert!(h.get_by_label("Bottom (mm)").is_focused());
    // A failed verification points to the Verify tab (its findings are there, not repeated).
    h.state_mut().begin(Scope::Calc("top".into()));
    let e = CommandError::new("verification_failed", "blocking findings");
    h.state_mut().msgs.error(&e, "job.run");
    let v = current(&h, "verification_failed");
    assert_eq!(
        h.state().message_target(v.seq),
        Some(Target::Verify("top".into()))
    );
    click(&mut h, "Commands");
    assert!(h.state_mut().locate_message(v.seq));
    assert_eq!(h.state().bottom_tab(), BottomTab::Verify);
    // The earlier calculation's messages were replaced by this one's.
    assert!(
        !h.state()
            .messages()
            .current()
            .iter()
            .any(|m| m.seq == line || m.seq == point)
    );
}
