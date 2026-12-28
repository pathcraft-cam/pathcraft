//! The Messages tab (M2b.3): the rule of what clears a message, where messages point, the
//! explanations, and the tab, badge and toast in the headless harness.

use super::*;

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
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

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
            at: None,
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
    // The toast tells the root cause, in plain words (M2b.11).
    let t = m.toast().unwrap();
    assert_eq!(
        (t.seq, t.title.as_str(), t.text.as_str(), t.more),
        (top.seq, "Value out of range", "Max below min.", 0)
    );
    assert_eq!(m.root(top.seq).map(|r| r.seq), Some(child.seq));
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
    crate::harness::pick_file(&mut h, "Open…", crate::abs!("/w/missing.pcjob.json"));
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
    h.get_by_label("Error: File cannot be opened or saved");
    // The toast opens the tab, which shows the message, its explanation and what to do.
    click(&mut h, "Show messages");
    assert_eq!(h.state().bottom_tab(), BottomTab::Messages);
    assert!(h.state().messages().toast().is_none());
    assert!(h.query_by_label("Show messages").is_none());
    // The headline, the cause (the file's name, not its path) and what to do; the code and
    // the message as reported are folded into the details (M2b.11).
    h.get_by_label("File cannot be opened or saved");
    h.get_by_label("· job file");
    h.get_by_label_contains("Cannot read missing.pcjob.json");
    let x = explain("io").unwrap();
    h.get_by_label(&format!("What to do: {}", x.action));
    assert!(
        h.query_by_label_contains(&format!(
            "io: cannot read {}/w/missing.pcjob.json",
            crate::harness::DRIVE
        ))
        .is_none()
    );
    crate::harness::open_message_details(&mut h);
    h.get_by_label_contains(&format!(
        "io: cannot read {}/w/missing.pcjob.json",
        crate::harness::DRIVE
    ));
    h.get_by_label("code io · command job.open · job file");
    // It points at nothing the app can show: its button copies the details.
    assert!(h.query_by_label(SHOW_FIELD).is_none());
    click(&mut h, COPY_DETAILS);
    // The control channel's ui.state has it.
    let s = crate::control::ui_state(h.state_mut());
    assert_eq!(s["messages"]["counts"]["errors"], 1);
    assert_eq!(s["messages"]["current"][0]["code"], "io");
    assert_eq!(s["messages"]["current"][0]["title"], x.title);
    assert_eq!(s["messages"]["current"][0]["action"], x.action);
    assert_eq!(s["messages"]["current"][0]["locatable"], false);
    assert_eq!(s["messages"]["current"][0]["headline"], x.title);
    assert!(
        s["messages"]["current"][0]["cause"]
            .as_str()
            .unwrap()
            .starts_with("Cannot read missing.pcjob.json")
    );
    assert_eq!(s["messages"]["current"][0]["scope"], "job file");
}

/// The owner's `.stp` case (#106 fixed the shell; the error is constructed here as the owner
/// saw it): a `job.edit` whose part names the format `stp` is refused with `invalid_job` and,
/// under it, `parse` at the params' patch ("unknown variant `stp`, expected one of …"). The
/// root cause comes first, in plain words: no code, command id, pointer or serde words in the
/// headline or the cause, nothing about a file's line and column, and the summary "the edit is
/// rejected" folded with the code, command and pointer into the details, which keep all of it
/// (M2b.11, findings M1 and M2 of the UI review).
#[test]
fn the_stp_case_reads_as_its_root_cause_in_plain_words() {
    let mut h = ui();
    click(&mut h, "Start a new job");
    crate::harness::stp_params_error(h.state_mut());
    h.run();
    // The toast already tells the root cause.
    let t = h.state().messages().toast().cloned().unwrap();
    let x = &pathcraft_engine::explain::PARSE_IN_PARAMS;
    assert_eq!((t.title.as_str(), t.text.as_str()), (x.title, x.meaning));
    h.get_by_label(&format!("Error: {}", x.title));
    click(&mut h, "Show messages");
    let summary = current(&h, "invalid_job");
    let m = current(&h, "parse");
    assert_eq!(m.part_of, Some(summary.seq));
    assert!(m.text.contains("unknown variant `stp`"), "{}", m.text);
    assert_eq!(m.explanation(), Some(x));
    assert_ne!(Some(x), explain("parse"));
    // One card: the root cause's headline, cause and what to do; not the summary's.
    h.get_by_label(x.title);
    h.get_by_label(x.meaning);
    h.get_by_label(&format!("What to do: {}", x.action));
    assert!(h.query_by_label("Problem in the job").is_none());
    assert_eq!(h.get_all_by_label(DETAILS).count(), 1);
    for (what, text) in [("headline", m.headline()), ("cause", m.cause())] {
        assert!(pathcraft_engine::explain::is_plain(&text), "{what}: {text}");
        for word in [
            "parse",
            "params",
            "/patch",
            "variant",
            "job.edit",
            "line and column",
        ] {
            assert!(!text.contains(word), "{what} says {word:?}: {text}");
        }
    }
    assert!(
        h.query_by_label_contains("at the line and column given")
            .is_none(),
        "the file explanation is shown"
    );
    // The details keep everything: the codes, the command, the pointer, both messages.
    crate::harness::open_message_details(&mut h);
    for line in [
        m.line(),
        "code parse · command job.edit · import".to_owned(),
        summary.line(),
        "code invalid_job · command job.edit · import".to_owned(),
    ] {
        h.get_by_label(&line);
    }
    assert!(m.line().contains("(at params /patch)"), "{}", m.line());
    // Nothing to locate: the button copies the details.
    click(&mut h, COPY_DETAILS);
}

/// A malformed request (`invalid_params`, here `part.import` without its path) is shown in
/// plain words too, its serde message and the parameter in the details.
#[test]
fn a_params_error_is_shown_in_plain_words() {
    let mut h = ui();
    click(&mut h, "Start a new job");
    let shell = h.state_mut();
    shell.begin(Scope::Import);
    assert!(
        shell
            .act("part.import", json!({ "units_in_file": "mm" }))
            .is_none()
    );
    h.run();
    click(&mut h, "Show messages");
    let m = current(&h, "invalid_params");
    assert!(m.text.contains("`path`"), "{}", m.text);
    let x = explain("invalid_params").unwrap();
    assert_eq!(
        (m.headline(), m.cause()),
        (x.title.to_owned(), x.meaning.to_owned())
    );
    h.get_by_label(x.title);
    h.get_by_label(x.meaning);
    assert!(h.query_by_label_contains("`path`").is_none());
    crate::harness::open_message_details(&mut h);
    h.get_by_label(&m.line());
    h.get_by_label("code invalid_params · command part.import · import");
}

/// A part that cannot be read, dropped while no job is open, leaves no new empty job behind:
/// the file is read before the job is started (finding M8 of the UI review). Its error names
/// the file, and a part that reads starts the job as before.
#[test]
fn a_failed_import_leaves_no_new_job() {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host.files.insert(
        crate::abs!("/w/broken.stl").to_owned(),
        b"this is not an STL file\n".to_vec(),
    );
    let mut h = harness_sized(shell_with(host), TALL);
    let from = h.state().log().len();
    Script::new(&mut h).drop_files("Drop a part file", &[crate::abs!("/w/broken.stl")]);
    assert!(h.state().job().is_none(), "a job was left behind");
    let ran: Vec<&str> = h.state().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ran, ["part.import"]);
    let m = current(&h, "import_failed");
    assert_eq!(m.scope, Scope::Drop);
    assert!(m.cause().starts_with("broken.stl: "), "{}", m.cause());
    // The start screen stays, with the error in the toast.
    h.get_by_label("Start a new job");
    h.get_by_label(&format!("Error: {}", m.headline()));
    // A missing file is the same.
    Script::new(&mut h).drop_files("Drop a part file", &[crate::abs!("/w/missing.stl")]);
    assert!(h.state().job().is_none());
    current(&h, "io");
    // A part that reads starts its job.
    Script::new(&mut h).drop_files("Drop a part file", &[PART_PATH]);
    assert_eq!(h.state().job().unwrap()["parts"][0]["id"], "plate");
}

/// An error with several problems listed under it: the toast tells the first and counts the
/// others, the tab shows the summary and each problem as its own card.
#[test]
fn several_problems_are_each_shown_under_their_summary() {
    let mut m = Messages::default();
    m.begin(Scope::Edit("new-tool".into()));
    let parent = m.push(
        Severity::Error,
        code::FIELDS_TO_FIX,
        "2 required fields are empty; nothing was sent",
        None,
        None,
    );
    m.field(
        "new-tool",
        "/name",
        "Tool description: required",
        Some("Tool description"),
        parent,
    );
    m.field(
        "new-tool",
        "/tool/d",
        "Cutter diameter (mm): required",
        Some("Cutter diameter (mm)"),
        parent,
    );
    let t = m.toast().unwrap();
    assert_eq!(
        (t.title.as_str(), t.text.as_str(), t.more),
        (
            "Required: Tool description",
            "Tool description: required.",
            1
        )
    );
    let codes: Vec<(&str, Option<u64>)> = m
        .current()
        .iter()
        .map(|x| (x.code.as_str(), x.part_of))
        .collect();
    assert_eq!(
        codes,
        [
            (code::FIELDS_TO_FIX, None),
            (code::REQUIRED_FIELD, parent),
            (code::REQUIRED_FIELD, parent),
        ]
    );
}

/// The 25 codes met most often have copy written for people who run CNC machines (M2b.11):
/// a headline without a full stop, and a meaning and an action that end with one, all in plain
/// words (no command ids, parameters, pointers or the job format's terms).
///
/// How they were chosen: the codes of the corpus runs (`pathcraft-cli run` on every corpus
/// job: `bounding_box`, `verify_part`, `unreachable`, `ignored_leftover`), the codes the UI
/// review's walkthroughs met (C02–C34: `invalid_job`, `parse` in params, `import_failed`,
/// `unknown_file_type`, `invalid_field`, `invalid_value`, `verification_failed`, `gouge`,
/// `unexpected_leftover`, `unsaved_changes`, `export_locked`, `io`, `import_warning`), then the
/// codes the workspace's tests raise most often (`unsupported_axis_mode`, `unsupported`,
/// `invalid_params`, `fixture_contact`, `nothing_to_cut`, `too_large`, `unknown_reference`,
/// `envelope`), until 25.
#[test]
fn the_most_frequent_codes_are_written_for_people() {
    const WRITTEN: [&str; 25] = [
        "invalid_value",
        "unsupported_axis_mode",
        "unexpected_leftover",
        "unsupported",
        "gouge",
        "invalid_params",
        "parse",
        "invalid_job",
        "fixture_contact",
        "unreachable",
        "io",
        "nothing_to_cut",
        "verification_failed",
        "import_failed",
        "too_large",
        "bounding_box",
        "verify_part",
        "unknown_reference",
        "envelope",
        "ignored_leftover",
        "unsaved_changes",
        "import_warning",
        code::INVALID_FIELD,
        code::EXPORT_LOCKED,
        code::UNKNOWN_FILE_TYPE,
    ];
    let params = Location::Param {
        pointer: "/patch".into(),
    };
    let mut copy: Vec<&Explanation> = WRITTEN.iter().filter_map(|c| explanation(c)).collect();
    assert_eq!(copy.len(), WRITTEN.len());
    copy.extend(explanation_at("parse", Some(&params)));
    copy.extend([code::REQUIRED_FIELD, code::FIELDS_TO_FIX].map(|c| explanation(c).unwrap()));
    for x in copy {
        for text in [x.title, x.meaning, x.action] {
            assert!(
                pathcraft_engine::explain::is_plain(text),
                "{}: {text}",
                x.code
            );
            for word in ["PathCraft bug", "command", "Locate", "Commands tab"] {
                assert!(!text.contains(word), "{}: {word:?} in {text}", x.code);
            }
        }
        assert!(!x.title.ends_with('.'), "{}", x.code);
        assert!(
            x.meaning.ends_with('.') && x.action.ends_with('.'),
            "{}",
            x.code
        );
    }
}

/// A toast goes by itself after a few seconds of the UI's clock.
#[test]
fn the_toast_goes_after_a_few_seconds() {
    let mut h = ui();
    crate::harness::pick_file(&mut h, "Open…", crate::abs!("/w/missing.pcjob.json"));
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
        .find(|m| matches!(&m.location, Some(Location::Job { pointer, .. }) if pointer.ends_with("/heights/step_down")))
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
    // Another node of the job tree, then none; Locate brings the operation back and focuses
    // the field.
    click(&mut h, "Properties of top");
    h.state_mut().ws.selection = Selection::None;
    h.run();
    click(&mut h, "Messages");
    // The root cause's card (the summary folded into it) and its one button.
    h.get_by_label(SHOW_FIELD).click();
    h.run();
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    assert_eq!(
        h.get_by_label("Operation pocket")
            .accesskit_node()
            .toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert!(h.get_by_label("Step down (mm)").is_focused());
    // The message in the tab, and beside the field, in plain words.
    assert_eq!(h.get_all_by_label_contains(&problem.cause()).count(), 2);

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
