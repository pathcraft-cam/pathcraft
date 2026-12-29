//! UI tests of M2.5: the bottom panel (Verify, G-code, Commands), the status bar and Export,
//! with the verification-visibility rules of architecture §9.1 (the M2 exit criterion), driven
//! through the headless harness.

use crate::BottomTab;
use crate::Dispatch;

use crate::Selection;
use crate::Shell;
use crate::findings::GcodeRef;
use crate::findings::Level;
use crate::findings::count_of;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::LIBRARY;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::view3d::ViewState;
use pathcraft_engine::Ctx;
use pathcraft_engine::Host;
use pathcraft_engine::Registry;
use serde_json::Value;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const STAR_JOB: &str = include_str!("../../../corpus/14-star-pocket/job.json");
const STAR_DXF: &[u8] = include_bytes!("../../../corpus/14-star-pocket/part.dxf");

/// Files in memory that the test can still read after the shell took its dispatch.
#[derive(Clone, Default)]
pub(crate) struct Files(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl Files {
    pub(crate) fn with(files: &[(&str, &[u8])]) -> Files {
        let f = Files::default();
        for (path, bytes) in files {
            f.0.borrow_mut().insert((*path).to_owned(), bytes.to_vec());
        }
        f
    }

    pub(crate) fn get(&self, path: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(path).cloned()
    }

    pub(crate) fn written(&self) -> Vec<String> {
        self.0
            .borrow()
            .keys()
            .filter(|k| k.ends_with(".nc"))
            .cloned()
            .collect()
    }
}

impl Host for Files {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.get(path)
            .ok_or_else(|| format!("{path}: no such file"))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

/// The registry over `files` with the repository's machine library.
pub(crate) fn dispatch(files: &Files) -> EngineDispatch {
    let mut machines = BTreeMap::new();
    for text in LIBRARY {
        let m = pathcraft_job::Machine::from_json(text).unwrap();
        machines.insert(m.id.clone(), m);
    }
    EngineDispatch {
        registry: Registry::new(),
        ctx: Ctx::new(Box::new(files.clone()), machines),
    }
}

/// The shell over `files`, with a file dialog that cancels (the tests that pick a file answer
/// it with `harness::pick_file`).
pub(crate) fn ui(files: &Files) -> Harness<'static, Shell> {
    let shell = Shell::new(Box::new(dispatch(files)))
        .with_dialog(Box::new(crate::harness::FakeDialog::default()));
    let mut h = Harness::builder()
        .with_size([1400.0, 1000.0])
        .with_theme(egui::Theme::Dark)
        .build_ui_state(|ui: &mut egui::Ui, shell: &mut Shell| shell.ui(ui), shell);
    crate::apply_style(&h.ctx);
    h.run();
    h
}

pub(crate) fn click(h: &mut Harness<'_, Shell>, label: &str) {
    crate::harness::Script::new(h).click(label);
}

/// The corpus block (100 × 60 × 20 mm) faced 1 mm down, with the stock `stock_x` long in X
/// and optionally a clamp in the facing passes' way.
pub(crate) fn block_job(stock_x: f64, clamp: bool) -> Value {
    let mut setup = json!({
        "id": "top",
        "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [stock_x, 60, 21] } }, "material": "aluminium" },
        "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
        "operations": [{
            "id": "op-1", "tool": "flat6", "kind": { "facing": {} },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
        }]
    });
    if clamp {
        setup["fixtures"] = json!([{ "name": "clamp", "shape": { "box": { "min": [102, 20, 0], "max": [112, 40, 25] } } }]);
    }
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": { "path": crate::abs!("/w/part.stl"), "sha256": pathcraft_engine::sha256::hex(BLOCK_STL), "format": "stl" }
        }],
        "setups": [setup]
    })
}

pub(crate) fn block_files() -> Files {
    Files::with(&[(crate::abs!("/w/part.stl"), BLOCK_STL)])
}

/// Opens `job` in the shell's session the way the Job tab does, then reads it back.
pub(crate) fn open(h: &mut Harness<'_, Shell>, job: Value) {
    let opened = h.state_mut().edit("job.open", json!({ "job": job }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
}

/// The Verify tab's warning rows: each has Acknowledge, or says it is acknowledged.
fn warning_rows(h: &Harness<'_, Shell>) -> usize {
    h.query_all_by_label("Acknowledge").count() + h.query_all_by_label("acknowledged").count()
}

/// The exit criterion "export is disabled while verification fails": a facing pass runs into
/// a clamp, the oracle blocks the program, export stays locked with the reason in the program
/// bar's Export G-code… (M2g.10), nothing is written, and the blocking findings are listed and can be
/// located. Removing the clamp leaves the setup out of date: Export asks to recalculate first
/// (D61, M2b.23), and nothing of the failed calculation is written.
#[test]
fn export_is_disabled_while_verification_fails() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, true));
    // The path the save dialog picked last (the export below runs without the dialog).
    h.state_mut().panel.export_path = crate::abs!("/out/block.nc").into();
    let export = |h: &mut Harness<'_, Shell>| {
        h.get_by_label("Export G-code…")
            .accesskit_node()
            .is_disabled()
    };
    // Before the first calculation the program bar offers Calculate only (M2g.10).
    assert!(h.query_by_label("Export G-code…").is_none());
    assert_eq!(
        h.state().export_lock().as_deref(),
        Some("the program is not calculated yet")
    );

    click(&mut h, "Calculate all");
    let lock = h.state().export_lock().unwrap();
    assert!(lock.starts_with("the program failed with "), "{lock}");
    assert!(export(&mut h));
    // The reason is in the button's tooltip, the verdict beside it (M2g.10).
    h.get_by_label("Export G-code…").hover();
    h.run();
    assert_eq!(
        h.get_all_by_label(&format!("Export locked: {lock}"))
            .count(),
        1
    );

    // Export refuses (the button is disabled; the action itself checks again) and nothing
    // is written.
    h.state_mut().export();
    assert!(matches!(&h.state().panel.last_export, Some(Err(e)) if e.starts_with("Export locked")));
    assert!(files.written().is_empty());
    assert!(
        !h.state()
            .log()
            .iter()
            .any(|r| r.params.get("output").is_some())
    );

    // The Verify tab lists the oracle's blocking findings with their points: job.run reports
    // the failure, sim.render_png the report of the failing program.
    let ids: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    assert!(
        ids.windows(2).any(|w| w == ["job.run", "sim.render_png"]),
        "{ids:?}"
    );
    let r = h.state().verify_report().unwrap();
    assert_eq!(r.pass, Some(false));
    // The verdict and the lock in the same words, with the report's count (M2b.12).
    let blocks = r.total(Level::Block);
    assert!(blocks >= r.count(Level::Block) as u64 && blocks > 0);
    let words = format!("failed with {}", count_of(blocks, "blocking finding"));
    assert_eq!(lock, format!("the program {words}"));
    h.get_by_label(&format!("Verification: {words}"));
    h.get_by_label_contains(&format!("last result: the program {words}"));
    h.get_by_label(&format!("Blocking (no program is written) ({blocks})"));
    // Grouped by operation and kind: the clamp findings are the facing operation's.
    h.get_by_label_contains("Tool hits a clamp · op-1 · facing · flat6 (");
    assert!(
        r.findings
            .iter()
            .filter(|f| f.code == "fixture_contact" && f.gcode.is_some())
            .all(|f| f.op.as_deref() == Some("op-1"))
    );
    // The G-code tab has no program to show.
    click(&mut h, "G-code");
    h.get_by_label_contains("No program: the last calculation failed");
    assert!(h.state().program_files("top").is_empty());

    // Click-to-locate: the view centres on the first finding's point and marks it.
    click(&mut h, "Verify");
    // The first row is the first finding of the first group (M2b.12).
    let r = h.state().verify_report().unwrap();
    let first = r.findings[r.groups()[0].listed[0]].clone();
    let point = first.point.unwrap();
    h.get_all_by_label("Locate").next().unwrap().scroll_to_me();
    h.run();
    h.get_all_by_label("Locate").next().unwrap().click();
    h.run();
    assert_eq!(h.state().view().camera().target, point);
    // An oracle finding names its operation now: Locate selects it too.
    assert_eq!(h.state().selection(), &Selection::Op("op-1".into()));
    assert_eq!(h.state().view().marker(), Some(point));

    // Without the clamp the setup is out of date: Export asks to recalculate first (D61), and
    // the old findings are no longer listed as the job's.
    let removed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "remove", "path": "/setups/0/fixtures" }] }),
    );
    assert!(removed.is_some());
    h.run();
    assert_eq!(
        h.state().export_block(),
        Some(crate::status_bar::ExportBlock::OutOfDate(
            "1 of 1 operations are out of date".into()
        ))
    );
    assert_eq!(h.state().export_lock(), None);
    h.state_mut().export();
    h.run();
    assert!(h.state().recalculate_prompt().is_some());
    assert!(files.written().is_empty());
    click(&mut h, crate::export::CANCEL);
    assert!(files.written().is_empty());
    assert!(h.state().verify_report().is_none());
    h.get_by_label_contains("The job changed since the program was calculated");
    click(&mut h, "Calculate all");
    assert_eq!(h.state().export_lock(), None);
    let verdict = h.state().verdict("top").unwrap();
    assert!(verdict.passed(), "{verdict:?}");
    // The program bar says the verdict (M2g.10), in its colour.
    h.get_by_label(&format!("Verified: {}", verdict.words()));
    assert_eq!(
        h.state().program_bar().map(|b| b.color),
        Some(verdict.severity().color())
    );
    assert!(!export(&mut h));
}

/// The exit criterion "a warning stays visible until the job changes": the oracle's leftover
/// warning stays listed through tab switches, other commands and its acknowledgement, goes
/// when the job changes, and comes back (still acknowledged) when an undo returns to the job
/// that was calculated.
#[test]
fn a_warning_stays_visible_until_the_job_changes() {
    let files = block_files();
    let mut h = ui(&files);
    // The stock is 10 mm longer than the part: facing leaves the strip beside it.
    open(&mut h, block_job(110.0, false));
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().export_lock(),
        None,
        "a warning does not lock export"
    );
    let warnings = h.state().verify_report().unwrap().count(Level::Warning);
    assert!(warnings > 0);
    assert_eq!(warning_rows(&h), warnings);
    // D57: a leftover is a warning; the verdict says so in the warning colour, the same words
    // in the Verify tab, the job tree and the program bar, and export needs no acknowledgement.
    let total = h.state().verify_report().unwrap().total(Level::Warning);
    h.get_by_label(&format!("Warnings ({total})"));
    let words = format!("passed with {}", count_of(total, "warning"));
    let verdict = h.state().verdict("top").unwrap();
    assert_eq!(verdict.words(), words);
    assert_eq!(verdict.severity(), crate::theme::Severity::Warning);
    h.get_by_label(&format!("Verification: {words}"));
    h.get_by_label_contains(&format!("last result: the program {words}"));
    h.get_by_label(&format!("Verified: {words}"));
    assert_eq!(
        h.state().program_bar().map(|b| b.color),
        Some(crate::theme::color::WARNING),
        "never a clean pass while warnings stand"
    );
    // The cycle-time estimate beside the report (M4.10).
    h.get_by_label_contains("Estimated cycle time ");
    h.get_by_label_contains("Material left over · whole program (");

    // Acknowledged, it stays listed, marked as acknowledged.
    click(&mut h, "Acknowledge");
    assert_eq!(
        h.state().verify_report().unwrap().open_warnings(),
        warnings - 1
    );
    assert_eq!(warning_rows(&h), warnings);
    h.get_by_label("acknowledged");

    // Other tabs, other commands, and back: still there.
    for tab in ["G-code", "Commands", "Verify", "Toolpaths", "Job"] {
        click(&mut h, tab);
    }
    h.state_mut().refresh_view();
    h.state_mut()
        .call("job.validate", json!({ "session": true }))
        .unwrap();
    h.run();
    assert_eq!(warning_rows(&h), warnings);
    h.get_by_label("acknowledged");

    // The job changes: the warning is no longer the job's, and the tab says why.
    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    assert!(changed.is_some());
    h.run();
    assert_eq!(warning_rows(&h), 0);
    h.get_by_label_contains("The job changed since the program was calculated: the ");

    // Undo returns to the calculated job: the warning and its acknowledgement are back.
    click(&mut h, "Undo");
    assert_eq!(warning_rows(&h), warnings);
    h.get_by_label("acknowledged");
}

/// The exit criterion "units, bounding box, machine and dialect are shown": the status bar
/// shows them for the open job and follows a change of machine.
#[test]
fn units_bounding_box_machine_and_dialect_are_shown() {
    let files = block_files();
    let mut h = ui(&files);
    for item in ["Units: mm", "Part: none", "Machine: none", "Dialect: none"] {
        h.get_by_label(item);
    }
    open(&mut h, block_job(100.0, false));
    // The part and stock in the setup's workpiece frame (origin at the stock's top corner).
    for item in [
        "Units: mm",
        "Part: 100 × 60 × 20 mm (X 0…100, Y 0…60, Z -21…-1)",
        "Stock: 100 × 60 × 21 mm (X 0…100, Y 0…60, Z -21…0)",
        "Machine: generic-grbl-300x300 (Generic GRBL router 300x300)",
        "Dialect: grbl-1.1",
        "Axes: X Y Z",
    ] {
        h.get_by_label(item);
    }
    // The items (as `ui.state` lists them): units first, then the boxes, the machine, its
    // dialect and axes, the export state, the job's status (M2f.1). On the bar (M2b.8) the
    // job's status comes first, then the machine, its dialect and axes, the units, the stock
    // and the part, on one line; the export state is the program bar's (M2g.10).
    let items = h.state().status_items();
    assert_eq!(items.len(), 8);
    assert_eq!(items[0], "Units: mm");
    assert_eq!(items[6], "Export locked: the program is not calculated yet");
    assert!(items[7].starts_with("Job status: "), "{items:?}");
    assert!(h.query_by_label(&items[6]).is_none(), "{items:?}");
    let shown: Vec<egui::Rect> = [7, 3, 4, 5, 0, 2, 1]
        .iter()
        .map(|&i| h.get_by_label(&items[i]).rect())
        .collect();
    let y = shown[0].center().y;
    for w in shown.windows(2) {
        assert!(w[0].left() < w[1].left(), "{shown:?}");
        assert!((w[1].center().y - y).abs() < 1.0, "one line: {shown:?}");
    }

    // Another machine from the library: the bar follows.
    let changed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/machine", "value": { "ref": { "id": "generic-linuxcnc-400x300" } } }] }),
    );
    assert!(changed.is_some());
    h.run();
    h.get_by_label("Machine: generic-linuxcnc-400x300 (Generic LinuxCNC mill 400x300)");
    h.get_by_label("Dialect: linuxcnc");

    // An inline machine: its own name, dialect and axes.
    let mut machine: Value = serde_json::from_str(LIBRARY[1]).unwrap();
    machine.as_object_mut().unwrap().remove("$schema");
    machine["id"] = json!("my-mill");
    machine["name"] = json!("My mill");
    let changed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/machine", "value": { "inline": machine } }] }),
    );
    assert!(changed.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    h.get_by_label("Machine: my-mill (My mill)");
    h.get_by_label("Dialect: linuxcnc");
    h.get_by_label("Axes: X Y Z");
}

/// Export writes exactly the program that was verified and shown: the file is byte for byte
/// the text of `job.run` without an output, run on a fresh session.
#[test]
fn export_writes_exactly_the_verified_program() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    assert!(
        !h.get_by_label("Export G-code…")
            .accesskit_node()
            .is_disabled()
    );
    crate::harness::pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    let last = h.state().log().last().unwrap();
    assert_eq!(last.id, "job.run");
    assert_eq!(
        last.params,
        json!({ "session": true, "setup": "top", "output": crate::abs!("/out/block.nc") })
    );
    assert!(
        matches!(&h.state().panel.last_export, Some(Ok(s)) if s.starts_with(&format!("Wrote the program: {}/out/block.nc (T1, ", crate::harness::DRIVE))),
        "{:?}",
        h.state().panel.last_export
    );
    // What it wrote: the export's toast (D62).
    assert!(h.state().export_toast().is_some());
    h.get_by_label_contains("block.nc: T1, ");
    let written = files.get(crate::abs!("/out/block.nc")).unwrap();

    // The program the G-code tab shows, and job.run's text on a fresh session.
    let shown = h.state().program_files("top");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1.as_bytes(), written.as_slice());
    let mut fresh = dispatch(&block_files());
    let v = fresh
        .invoke("job.run", json!({ "job": block_job(100.0, false) }))
        .unwrap();
    assert_eq!(
        v["value"]["files"][0]["text"].as_str().unwrap().as_bytes(),
        written.as_slice()
    );
    assert_eq!(files.written(), [crate::abs!("/out/block.nc")]);
}

/// Click-to-locate: a warning on an operation selects its node in the job tree; a finding on a
/// G-code line opens the G-code tab at that line.
#[test]
fn click_to_locate_selects_the_operation_and_shows_the_line() {
    let mut job: Value = serde_json::from_str(STAR_JOB).unwrap();
    job["parts"][0]["source"]["path"] = json!(crate::abs!("/w/star.dxf"));
    let op = job["setups"][0]["operations"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let files = Files::with(&[(crate::abs!("/w/star.dxf"), STAR_DXF)]);
    let mut h = ui(&files);
    open(&mut h, job);
    click(&mut h, "Calculate all");
    let r = h.state().verify_report().unwrap();
    let i = r
        .findings
        .iter()
        .position(|f| f.code == "unreachable")
        .unwrap();
    assert_eq!(r.findings[i].op.as_deref(), Some(op.as_str()));
    assert_eq!(h.state().selection(), &Selection::None);
    assert!(h.state_mut().locate(i));
    h.run();
    assert_eq!(h.state().selection(), &Selection::Op(op.clone()));
    assert_eq!(h.state().selected_node(), Some(format!("Operation {op}")));
    assert!(
        h.get_by_label(&format!("Operation {op}"))
            .accesskit_node()
            .toggled()
            == Some(egui::accesskit::Toggled::True)
    );

    // A finding on a line of the program (as the oracle reports parser warnings): the G-code
    // tab opens at that line, highlighted and scrolled to.
    let lines = h.state().program_files("top")[0].1.lines().count();
    let line = lines - 2;
    let setup = "top".to_owned();
    let calc = h.state_mut().ws.calcs.get_mut(&setup).unwrap();
    calc.report.findings.push(crate::findings::Finding {
        level: Level::Warning,
        code: "gcode_warning".into(),
        message: "a test finding on a line".into(),
        oracle: true,
        op: None,
        point: None,
        gcode: Some(GcodeRef {
            file: 0,
            line,
            column: 1,
        }),
        file: Some("T1".into()),
        place: Some(format!("file T1 line {line}")),
    });
    let i = h.state().verify_report().unwrap().findings.len() - 1;
    assert!(h.state_mut().locate(i));
    h.run();
    assert_eq!(h.state().bottom_tab(), BottomTab::Gcode);
    assert_eq!(h.state().gcode_line(), (0, Some(line)));
    h.get_by_label(&format!("Current line: {line}"));
    let text = h.state().program_files("top")[0]
        .1
        .lines()
        .nth(line - 1)
        .unwrap()
        .to_owned();
    let label = format!("{line}  {text}");
    let row = h.get_by_label_contains(&label);
    assert_eq!(
        row.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True),
        "highlighted"
    );
}

/// The G-code tab shows the posted program read-only, with line numbers; the current line is
/// the hook playback sets (M2.6), and clicking a line makes it current.
#[test]
fn the_gcode_tab_shows_the_program_and_its_current_line() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "G-code");
    h.get_by_label("No program yet: it is not calculated");
    click(&mut h, "Calculate all");
    let text = h.state().program_files("top")[0].1.to_owned();
    let n = text.lines().count();
    h.get_by_label(&format!("T1 ({n} lines)"));
    let width = n.to_string().len();
    let first = text.lines().next().unwrap();
    h.get_by_label(&format!("{:>width$}  {first}", 1));

    // The hook: a line far down is made current, scrolled to and shown.
    h.state_mut().set_gcode_line(0, n);
    h.run();
    h.get_by_label(&format!("Current line: {n}"));
    let last = text.lines().last().unwrap();
    h.get_by_label(&format!("{n:>width$}  {last}")).click();
    h.run();
    assert_eq!(h.state().gcode_line(), (0, Some(n)));
    // Clicking another line makes it current.
    let second = text.lines().nth(n - 2).unwrap();
    h.get_by_label(&format!("{:>width$}  {second}", n - 1))
        .click();
    h.run();
    assert_eq!(h.state().gcode_line(), (0, Some(n - 1)));
}

/// The Commands tab: every command as its CLI call, copyable, and as the MCP call.
#[test]
fn commands_are_copyable_as_cli_and_mcp_calls() {
    let files = block_files();
    let mut h = ui(&files);
    click(&mut h, "Commands");
    let copied = |h: &Harness<'_, Shell>| -> Vec<String> {
        h.output()
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    };
    // One step runs a frame per queued event; the last one, the button's release, copies.
    h.get_all_by_label("Copy").next().unwrap().click();
    h.step();
    let cli = "pathcraft-cli call command.list '{}'";
    assert_eq!(copied(&h), [cli], "on the clipboard");
    assert_eq!(h.state().panel.copied.as_deref(), Some(cli));
    h.run();
    h.get_by_label(&format!("Copied: {cli}"));

    h.get_all_by_label("Copy MCP").nth(1).unwrap().click();
    h.run();
    assert_eq!(
        h.state().panel.copied.as_deref(),
        Some(r#"{"name":"machine_list","arguments":{}}"#)
    );
    click(&mut h, "Copy all");
    let all = h.state().panel.copied.clone().unwrap();
    assert_eq!(
        all,
        "pathcraft-cli call command.list '{}'\npathcraft-cli call machine.list '{}'\n\
         pathcraft-cli call tools.load '{}'"
    );
}

/// Bad input never panics: locating or acknowledging what is not there, a current line past
/// the end, a point that is not finite, exporting with nothing to export.
#[test]
fn bad_input_never_panics() {
    let files = block_files();
    let mut h = ui(&files);
    assert!(!h.state_mut().locate(0));
    assert!(!h.state_mut().acknowledge(0));
    h.state_mut().export();
    assert!(matches!(&h.state().panel.last_export, Some(Err(_))));
    open(&mut h, block_job(100.0, false));
    assert!(!h.state_mut().locate(usize::MAX));
    click(&mut h, "Calculate all");
    assert!(!h.state_mut().locate(usize::MAX));
    assert!(!h.state_mut().acknowledge(usize::MAX));
    h.state_mut().set_gcode_line(usize::MAX, usize::MAX);
    click(&mut h, "G-code");
    h.state_mut().set_gcode_line(0, usize::MAX);
    h.run();
    h.state_mut().set_gcode_line(0, 0);
    h.run();
    assert!(!h.state_mut().view_mut().look_at([f64::NAN, 0.0, 0.0]));
    assert!(matches!(h.state().view().state(), ViewState::Ready(_)));
    // An export without a path is an error, and nothing is written.
    h.state_mut().panel.export_path = "   ".into();
    h.state_mut().export();
    assert!(matches!(&h.state().panel.last_export, Some(Err(e)) if e.contains("output file")));
    assert!(files.written().is_empty());
}

/// The Commands tab scrolled to its end stays still while the wheel keeps scrolling down and
/// the pointer moves, at the display scales Windows offers (a bug seen on Windows: the rows
/// jittered every frame).
#[test]
fn the_commands_tab_at_its_end_stays_still() {
    for (ppp, height) in [(1.0, 1000.0), (1.25, 777.0), (1.5, 863.0)] {
        commands_end_stays_still(ppp, height);
    }
}

fn commands_end_stays_still(ppp: f32, height: f32) {
    let files = block_files();
    let shell = Shell::new(Box::new(dispatch(&files)))
        .with_dialog(Box::new(crate::harness::FakeDialog::default()));
    let mut h = Harness::builder()
        .with_size([1400.0, height])
        .with_pixels_per_point(ppp)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(|ui: &mut egui::Ui, shell: &mut Shell| shell.ui(ui), shell);
    crate::apply_style(&h.ctx);
    h.run();
    click(&mut h, "Commands");
    for i in 0..200 {
        h.state_mut().log.push(crate::CommandRecord {
            id: "job.get".to_owned(),
            params: json!({ "n": i }),
            error: None,
            count: 1,
        });
    }
    h.run();
    let last_label = "pathcraft-cli call job.get '{\"n\":199}'";
    let anchor = h.get_by_label("Copy all").rect().center() + egui::vec2(0.0, 60.0);
    let wheel = || egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    // Scroll to the end, then let the scrolling settle.
    for _ in 0..30 {
        h.hover_at(anchor);
        h.event(wheel());
        h.step();
    }
    h.run();
    let at_end = h.get_by_label(last_label).rect();
    // The cause of the jitter: the rows must lie exactly as far apart as `show_rows` assumes
    // (before the fix 27 points against 25.5).
    let before = h
        .get_by_label("pathcraft-cli call job.get '{\"n\":198}'")
        .rect();
    let mut row = 0.0;
    // In a context of its own, styled like the shell's, so the harness's frames stay as they are.
    let ctx = egui::Context::default();
    crate::apply_style(&ctx);
    ctx.set_pixels_per_point(ppp);
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        row = crate::bottom_panel::commands_row_height(ui);
    });
    out.textures_delta.clear();
    let gap = ctx.global_style().spacing.item_spacing.y;
    assert!(
        (at_end.top() - before.top() - (row + gap)).abs() <= 1.0 / ppp,
        "scale {ppp}: rows {} apart, show_rows assumes {}",
        at_end.top() - before.top(),
        row + gap
    );
    let mut tops = Vec::new();
    // More wheel and pointer movement: the last row must not move.
    for i in 0..40 {
        h.hover_at(anchor + egui::vec2((i % 7) as f32, (i % 3) as f32));
        if i % 2 == 0 {
            h.event(wheel());
        }
        h.step();
        tops.push(h.get_by_label(last_label).rect().top());
    }
    assert!(
        tops.iter().all(|&t| t == at_end.top()),
        "scale {ppp}, height {height}: the last row moved: {tops:?} (settled at {})",
        at_end.top()
    );
}

/// M2m.2: the Verify tab's engagement lines say where a ball's engagement is measured.
#[test]
fn the_engagement_lines_say_where_a_ball_is_measured() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    click(&mut h, "Verify");
    h.get_by_label_contains("Largest radial engagement per operation");
    h.get_by_label(crate::bottom_panel::ENGAGEMENT_NOTE);
}

/// M2l.13: example 15 with a third tab fails against its fixed two-tab model with gouges; the
/// Verify tab says it is judged against that model, which may not match the edited operations,
/// and *Judge against the drawing* removes the setup's `verify_part`, after which the program
/// is judged against the part derived from the drawing and passes.
#[test]
fn a_setup_judged_against_a_fixed_model_offers_the_drawing() {
    let mut job: Value =
        serde_json::from_str(include_str!("../../../corpus/15-plate-two-tools/job.json")).unwrap();
    job["parts"][0]["source"]["path"] = json!(crate::abs!("/w/part.dxf"));
    job["parts"][1]["source"]["path"] = json!(crate::abs!("/w/part.stl"));
    job["setups"][0]["operations"][3]["kind"]["profile"]["tabs"]["count"] = json!(3);
    let files = Files::with(&[
        (
            crate::abs!("/w/part.dxf"),
            include_bytes!("../../../corpus/15-plate-two-tools/part.dxf"),
        ),
        (
            crate::abs!("/w/part.stl"),
            include_bytes!("../../../corpus/15-plate-two-tools/part.stl"),
        ),
    ]);
    let mut h = ui(&files);
    open(&mut h, job);
    click(&mut h, "Calculate all");
    let r = h.state().verify_report().unwrap();
    assert!(
        r.findings.iter().any(|f| f.oracle && f.code == "gouge"),
        "{:?}",
        r.findings
    );
    h.get_by_label_contains("judged against the fixed model `finished`");
    click(&mut h, crate::bottom_panel::JUDGE_AGAINST_DRAWING);
    let job = h.state().job().unwrap();
    assert!(job["setups"][0].get("verify_part").is_none(), "{job}");
    click(&mut h, "Calculate all");
    let r = h.state().verify_report().unwrap();
    assert!(
        r.findings.iter().all(|f| f.code != "gouge"),
        "{:?}",
        r.findings
    );
    assert!(
        h.query_by_label(crate::bottom_panel::JUDGE_AGAINST_DRAWING)
            .is_none()
    );
}

/// The offer is made only where the engine can derive a part (M2l.13): example 15 with its
/// outline a chamfer, judged against its fixed model, does not offer the drawing, which has no
/// bevel to judge a chamfer against.
#[test]
fn no_drawing_is_offered_where_no_part_can_be_derived() {
    let mut job: Value =
        serde_json::from_str(include_str!("../../../corpus/15-plate-two-tools/job.json")).unwrap();
    job["parts"][0]["source"]["path"] = json!(crate::abs!("/w/part.dxf"));
    job["parts"][1]["source"]["path"] = json!(crate::abs!("/w/part.stl"));
    let files = Files::with(&[
        (
            crate::abs!("/w/part.dxf"),
            include_bytes!("../../../corpus/15-plate-two-tools/part.dxf"),
        ),
        (
            crate::abs!("/w/part.stl"),
            include_bytes!("../../../corpus/15-plate-two-tools/part.stl"),
        ),
    ]);
    let mut h = ui(&files);
    open(&mut h, job.clone());
    assert_eq!(pathcraft_engine::drawing_judgement_refusal(&job, 0), None);
    assert!(h.state().fixed_model_of("top").is_some());
    // The outline a chamfer: the offer is gone, as the engine says.
    let mut chamfered = job;
    chamfered["setups"][0]["operations"][3]["kind"] = json!({ "chamfer": { "width": 1 } });
    chamfered["setups"][0]["operations"][3]["tool"] = json!("v90");
    chamfered["tools"].as_array_mut().unwrap().push(json!({
        "id": "v90",
        "tool": {
            "number": 4, "name": "90 degree V-bit",
            "cutter": { "kind": "vbit", "d": 12.7, "angle": 90, "tip_d": 0 },
            "flute_length": 12, "shank_d": 6.35, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        }
    }));
    assert!(pathcraft_engine::drawing_judgement_refusal(&chamfered, 0).is_some());
    let opened = h
        .state_mut()
        .edit("job.open", json!({ "job": chamfered, "discard": true }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    assert_eq!(h.state().fixed_model_of("top"), None);
    click(&mut h, "Calculate all");
    assert!(
        h.query_by_label(crate::bottom_panel::JUDGE_AGAINST_DRAWING)
            .is_none()
    );
}
