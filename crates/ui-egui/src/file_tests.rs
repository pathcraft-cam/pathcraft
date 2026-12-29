//! M2b.5: the file dialogs (through a fake), drag-and-drop, the recent files and the start
//! screen. The real dialog (rfd, in the app) cannot run headless; these tests drive the shell
//! through the same `FileDialog` trait the app implements.

use crate::Shell;
use crate::files::DialogRequest;
use crate::files::Example;
use crate::files::FileKind;
use crate::files::GCODE_FILTERS;
use crate::files::JOB_FILTERS;
use crate::files::MAX_RECENT;
use crate::files::MAX_RECENT_BYTES;
use crate::files::PART_EXTENSIONS;
use crate::files::PART_FILTERS;
use crate::files::Picked;
use crate::files::RECENT_NAME;
use crate::files::RecentFiles;
use crate::files::kind_of;
use crate::harness::EngineDispatch;
use crate::harness::FakeDialog;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::messages::Scope;
use crate::messages::code;
use pathcraft_engine::Severity;
use pathcraft_engine::commands::part::part_format;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/job.json");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const BRACKET_SVG: &[u8] = include_bytes!("../../../corpus/10-svg-bracket/part.svg");

const JOB: &str = crate::abs!("/w/07/job.json");

struct Fixture {
    h: Harness<'static, Shell>,
    dialog: FakeDialog,
    settings: MemSettings,
    files: SharedHost,
}

impl Fixture {
    /// The shell over the engine with the corpus files, a fake dialog and a settings store
    /// that holds `recent` (if given) as the stored recent files list.
    fn new(recent: Option<&[u8]>) -> Fixture {
        Fixture::with(recent, &[])
    }

    /// [`Fixture::new`] with `extra` files beside the corpus ones.
    fn with(recent: Option<&[u8]>, extra: &[(&str, &[u8])]) -> Fixture {
        Fixture::opening(recent, extra, Vec::new())
    }

    /// [`Fixture::with`], the app started with `open` on its command line.
    fn opening(
        recent: Option<&[u8]>,
        extra: &[(&str, &[u8])],
        open: Vec<Result<String, String>>,
    ) -> Fixture {
        let mut all: Vec<(&str, &[u8])> = vec![
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
            (crate::abs!("/w/plate.dxf"), POCKET_DXF),
            (crate::abs!("/w/block.stl"), BLOCK_STL),
            (crate::abs!("/w/bracket.svg"), BRACKET_SVG),
        ];
        all.extend_from_slice(extra);
        let files = SharedHost::with(&all);
        let dialog = FakeDialog::default();
        let settings = MemSettings::over(&files);
        if let Some(r) = recent {
            settings
                .store
                .borrow_mut()
                .insert(RECENT_NAME.into(), r.to_vec());
        }
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let example = Example {
            name: "07-pocket-rect".into(),
            job: JOB.into(),
            notes: "A pocket".into(),
            ..Example::default()
        };
        let shell = Shell::new(Box::new(engine))
            .with_dialog(Box::new(dialog.clone()))
            .with_settings(Box::new(settings.clone()))
            .with_examples(vec![example], None)
            .with_files_to_open(open);
        Fixture {
            h: harness_sized(shell, TALL),
            dialog,
            settings,
            files,
        }
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    fn drop(&mut self, paths: &[&str]) {
        Script::new(&mut self.h).drop_files("drop", paths);
    }

    /// The ids of the commands run since `from`, without the reads.
    fn ran(&self, from: usize) -> Vec<String> {
        self.h.state().log()[from..]
            .iter()
            .map(|r| r.id.clone())
            .filter(|id| id != "job.get" && id != "view.scene")
            .collect()
    }

    fn log_len(&self) -> usize {
        self.h.state().log().len()
    }

    /// The current errors and warnings of the Messages tab, one per line.
    fn message(&self) -> String {
        self.h.state().problem_lines().join("\n")
    }

    fn errors(&self) -> usize {
        self.h.state().messages().counts().errors
    }

    fn stored(&self) -> RecentFiles {
        let bytes = self.settings.store.borrow().get(RECENT_NAME).cloned();
        let (list, problems) = RecentFiles::parse(&bytes.unwrap_or_default());
        assert!(problems.is_empty(), "{problems:?}");
        list
    }

    fn asked(&self) -> Vec<(bool, DialogRequest)> {
        self.dialog.asked.borrow().clone()
    }
}

fn paths(r: &RecentFiles) -> Vec<&str> {
    r.entries().iter().map(|e| e.path.as_str()).collect()
}

/// Open… asks the dialog for a job file and opens what it picks with `job.open`; the file
/// becomes the first recent file, stored at once.
#[test]
fn open_picks_a_job_file_and_runs_job_open() {
    let mut f = Fixture::new(None);
    f.dialog.pick(JOB);
    let from = f.log_len();
    f.click("Open…");
    assert_eq!(f.ran(from), ["job.open"]);
    assert_eq!(
        f.h.state().log()[from].params,
        json!({ "path": JOB, "discard": false })
    );
    assert!(f.h.state().job().is_some(), "{}", f.message());
    let asked = f.asked();
    assert_eq!(asked.len(), 1);
    let (save, req) = &asked[0];
    assert!(!save);
    assert_eq!(req.filters, JOB_FILTERS);
    assert_eq!(paths(&f.stored()), [JOB]);
    // The next dialog starts in the open job's directory.
    f.click("Open…");
    assert_eq!(
        f.asked()[1].1.directory.as_deref(),
        Some(crate::abs!("/w/07"))
    );
}

/// A cancelled dialog runs nothing and says nothing; a dialog that fails says why, runs
/// nothing, and the typed path still works.
#[test]
fn cancel_does_nothing_and_a_failed_dialog_is_an_error() {
    let mut f = Fixture::new(None);
    let from = f.log_len();
    f.dialog.answer(Picked::Cancelled);
    f.click("Open…");
    assert!(f.ran(from).is_empty());
    assert!(f.h.state().messages().current().is_empty());
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Open…");
    assert!(f.ran(from).is_empty());
    assert!(
        f.message().contains("the file dialog failed: no portal"),
        "{}",
        f.message()
    );
    f.h.get_by_label_contains("file dialog failed: no portal");
    // The path prompt opened (M2l.14); cancelled, it runs nothing.
    f.click(crate::path_prompt::PATH_CANCEL);
    assert!(f.ran(from).is_empty());
    assert!(f.h.state().files.path_prompt.is_none());
    // A relative path from a dialog is refused before any command.
    f.dialog.pick("job.json");
    f.click("Open…");
    assert!(f.ran(from).is_empty());
    assert!(f.message().contains("relative path"), "{}", f.message());
    // An absolute one opens.
    f.dialog.pick(JOB);
    f.click("Open…");
    assert_eq!(f.ran(from), ["job.open"]);
    assert!(f.h.state().job().is_some());
}

/// A file of the wrong type picked in a dialog is an error naming what to do, and runs
/// nothing.
#[test]
fn a_wrong_file_type_is_refused() {
    let mut f = Fixture::new(None);
    let from = f.log_len();
    f.dialog.pick(crate::abs!("/w/block.stl"));
    f.click("Open…");
    assert!(f.ran(from).is_empty());
    assert!(
        f.message().contains("is a part, not a job file"),
        "{}",
        f.message()
    );
    f.dialog.pick(crate::abs!("/w/model.obj"));
    f.click("Open…");
    assert!(
        f.message().contains(".obj is not a file PathCraft reads"),
        "{}",
        f.message()
    );
    // The start screen's Import a part… with a job file.
    f.dialog.pick(JOB);
    f.click("Import a part…");
    assert!(f.ran(from).is_empty());
    assert!(
        f.message().contains("is a job file, not a part"),
        "{}",
        f.message()
    );
    let (_, req) = f.asked().pop().unwrap();
    assert_eq!(req.filters, PART_FILTERS);
    // Save as… to another extension than .json writes nothing.
    f.click("Start a new job");
    let from = f.log_len();
    f.dialog.pick(crate::abs!("/w/job.txt"));
    f.click("Save as…");
    assert!(f.ran(from).is_empty());
    assert!(
        f.message().contains("a job file ends in .json"),
        "{}",
        f.message()
    );
    assert!(!f.files.files().contains_key(crate::abs!("/w/job.txt")));
}

/// Save as… suggests the job's name, adds `.pcjob.json` to a bare name, and saves with
/// `job.save`; Save then writes the same file.
#[test]
fn save_as_picks_where_and_runs_job_save() {
    let mut f = Fixture::new(None);
    // The job is named in its inspector (nothing selected, M2c.9).
    f.click("New job");
    Script::new(&mut f.h).type_into("Job name", "bracket");
    f.click(crate::editors::APPLY_JOB);
    let from = f.log_len();
    f.dialog.pick(crate::abs!("/w/out/bracket"));
    f.click("Save as…");
    assert_eq!(f.ran(from), ["job.save"]);
    assert_eq!(
        f.h.state().log()[from].params,
        json!({ "path": crate::abs!("/w/out/bracket.pcjob.json") })
    );
    assert!(
        f.files
            .files()
            .contains_key(crate::abs!("/w/out/bracket.pcjob.json"))
    );
    let (save, req) = f.asked().pop().unwrap();
    assert!(save);
    assert_eq!(req.file_name.as_deref(), Some("bracket.pcjob.json"));
    assert_eq!(
        paths(&f.stored()),
        [crate::abs!("/w/out/bracket.pcjob.json")]
    );
    let from = f.log_len();
    f.click("Save");
    assert_eq!(f.ran(from), ["job.save"]);
    assert_eq!(f.h.state().log()[from].params, json!({}));
}

/// Export G-code… picks the output file (`.nc` added to a bare name) and exports through
/// `job.run` with `output`, like the typed path.
#[test]
fn export_picks_the_output_file() {
    let mut f = Fixture::new(None);
    f.click("Example: 07-pocket-rect");
    f.click("Calculate all");
    let from = f.log_len();
    f.dialog.pick(crate::abs!("/w/out/pocket"));
    f.click("Export G-code…");
    assert_eq!(f.ran(from), ["job.run"]);
    assert_eq!(
        f.h.state().log()[from].params["output"],
        crate::abs!("/w/out/pocket.nc")
    );
    assert!(
        f.files
            .files()
            .contains_key(crate::abs!("/w/out/pocket.nc")),
        "{}",
        f.message()
    );
    let (save, req) = f.asked().pop().unwrap();
    assert!(save);
    assert_eq!(req.filters, GCODE_FILTERS);
    assert_eq!(req.file_name.as_deref(), Some("07-pocket-rect.nc"));
}

/// A STEP part with the `.stp` extension, in any case, is imported through every way in (the
/// start screen's Import a part…, Import part…, the typed path, a drop) as a part whose format is
/// `step`. The shell used to copy the extension into the part entry (`"format": "stp"`), which
/// `job.edit` refused as a `parse` error at its patch, so no `.stp` part could be imported.
#[test]
fn stp_parts_are_imported_as_step_in_any_case() {
    let step = pathcraft_import::step::box_file([40.0, 30.0, 10.0], false).into_bytes();
    let mut f = Fixture::with(
        None,
        &[
            (crate::abs!("/w/a.stp"), &step),
            (crate::abs!("/w/B.STP"), &step),
            (crate::abs!("/w/c.Stp"), &step),
            (crate::abs!("/w/d.STP"), &step),
        ],
    );
    // No job open: the start screen's Import a part… starts one.
    f.dialog.pick(crate::abs!("/w/a.stp"));
    let from = f.log_len();
    f.click("Import a part…");
    assert_eq!(
        f.ran(from),
        ["part.import", "job.new", "job.edit"],
        "{}",
        f.message()
    );
    // Into the open job: the dialog (twice) and a drop.
    f.click("Geometry");
    f.dialog.pick(crate::abs!("/w/B.STP"));
    let from = f.log_len();
    f.click("Import part…");
    assert_eq!(f.ran(from), ["part.import", "job.edit"], "{}", f.message());
    f.dialog.pick(crate::abs!("/w/c.Stp"));
    let from = f.log_len();
    f.click("Import part…");
    assert_eq!(f.ran(from), ["part.import", "job.edit"], "{}", f.message());
    let from = f.log_len();
    f.drop(&[crate::abs!("/w/d.STP")]);
    assert_eq!(f.ran(from), ["part.import", "job.edit"], "{}", f.message());
    assert_eq!(f.errors(), 0, "{}", f.message());
    let parts: Vec<(String, String, String)> = f.h.state().job().unwrap()["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let s = |k: &str| p["source"][k].as_str().unwrap().to_owned();
            (p["id"].as_str().unwrap().to_owned(), s("path"), s("format"))
        })
        .collect();
    let want: Vec<(String, String, String)> = [
        ("a", crate::abs!("/w/a.stp")),
        ("B", crate::abs!("/w/B.STP")),
        ("c", crate::abs!("/w/c.Stp")),
        ("d", crate::abs!("/w/d.STP")),
    ]
    .iter()
    .map(|(id, path)| ((*id).into(), (*path).into(), "step".into()))
    .collect();
    assert_eq!(parts, want);
    // Every extension the shell offers is one the engine names a format for.
    for ext in PART_EXTENSIONS {
        for path in [
            format!("{}/w/p.{ext}", crate::harness::DRIVE),
            format!("{}/w/p.{}", crate::harness::DRIVE, ext.to_uppercase()),
        ] {
            assert_eq!(kind_of(&path), Some(FileKind::Part), "{path}");
            assert!(part_format(&path).is_some(), "{path}");
        }
    }
}

/// Dropping files: a job file opens the job; a part without a job starts a new one named after
/// it, with the job tab's machine; each part type is imported into the open job with
/// `part.import` and `job.edit`; with a job and parts together the job opens first.
#[test]
fn dropped_files_open_or_import_by_type() {
    let mut f = Fixture::new(None);
    // A part with no job open: a new job for it.
    let from = f.log_len();
    f.drop(&[crate::abs!("/w/block.stl")]);
    assert_eq!(f.ran(from), ["part.import", "job.new", "job.edit"]);
    assert_eq!(f.h.state().log()[from + 1].params["name"], "block");
    assert_eq!(
        f.h.state().log()[from + 1].params["machine"],
        "generic-grbl-300x300"
    );
    let job = f.h.state().job().unwrap();
    assert_eq!(job["parts"][0]["id"], "block");
    // Each part type, into the open job; the ones not in the host are io errors, said.
    for (path, ok) in [
        (crate::abs!("/w/plate.dxf"), true),
        (crate::abs!("/w/bracket.svg"), true),
        (crate::abs!("/w/model.3mf"), false),
        (crate::abs!("/w/model.step"), false),
        (crate::abs!("/w/model.STP"), false),
    ] {
        let from = f.log_len();
        f.drop(&[path]);
        let ran = f.ran(from);
        assert_eq!(
            ran.first().map(String::as_str),
            Some("part.import"),
            "{path}"
        );
        assert_eq!(f.h.state().log()[from].params["path"], path);
        if ok {
            assert_eq!(ran, ["part.import", "job.edit"], "{path}: {}", f.message());
        } else {
            assert_eq!(ran, ["part.import"], "{path}");
            assert!(f.message().contains(path), "{path}: {}", f.message());
        }
    }
    let ids: Vec<String> = f.h.state().job().unwrap()["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["block", "plate", "bracket"]);
    // A job file and a part together: the prompt asks first (M2b.14), and the whole drop waits
    // on it. Then the job opens (its unsaved edits discarded), and the part goes into it, the
    // pocket, which named no part, naming the job's first part in the same edit (M2m.1): every
    // message stays, in order. A second job file is refused, an unknown type is said.
    let from = f.log_len();
    f.drop(&[
        crate::abs!("/w/block.stl"),
        JOB,
        crate::abs!("/w/other.json"),
        crate::abs!("/w/notes.txt"),
    ]);
    assert!(f.ran(from).is_empty());
    assert!(f.h.state().unsaved_prompt().is_some());
    f.click(crate::basics::DONT_SAVE);
    assert_eq!(f.ran(from), ["job.open", "part.import", "job.edit"]);
    let job = f.h.state().job().unwrap();
    assert_eq!(job["meta"]["name"], "07-pocket-rect");
    assert_eq!(job["parts"].as_array().unwrap().len(), 2);
    let m = f.message();
    assert!(m.starts_with("unsaved_changes: "), "{m}");
    let infos: Vec<String> =
        f.h.state()
            .messages()
            .current()
            .iter()
            .map(|m| format!("{}: {}", m.code, m.text))
            .collect();
    assert!(
        infos.contains(
            &"ops_name_part: Operation pocket now names part plate, which it worked on as the \
              job's only part"
                .to_owned()
        ),
        "{infos:?}"
    );
    assert!(
        m.contains(crate::abs!("/w/other.json: only one job opens at a time")),
        "{m}"
    );
    assert!(m.contains(".txt is not a file PathCraft reads"), "{m}");
    assert!(f.errors() > 0);
    // One drop is one action: its messages are of the drop, and the next drop replaces them.
    assert!(
        f.h.state()
            .messages()
            .current()
            .iter()
            .all(|m| m.scope == Scope::Drop),
        "{m}"
    );
    // A job file that does not open: the parts dropped with it are not imported elsewhere.
    // (The import above changed the open job, so the prompt asks first.)
    let from = f.log_len();
    f.drop(&[crate::abs!("/w/missing.json"), crate::abs!("/w/plate.dxf")]);
    assert!(f.h.state().unsaved_prompt().is_some());
    f.click(crate::basics::DONT_SAVE);
    assert_eq!(f.ran(from), ["job.open"]);
    assert!(f.message().contains("not imported"), "{}", f.message());
    // Two parts that fail in one drop: both errors stay, one import does not replace the
    // other's.
    f.drop(&[crate::abs!("/w/model.3mf"), crate::abs!("/w/model.step")]);
    let m = f.message();
    assert!(
        m.contains(crate::abs!("/w/model.3mf")) && m.contains(crate::abs!("/w/model.step")),
        "{m}"
    );
    assert!(!m.contains("not imported"), "{m}");
    // A path that is not absolute (as a browser hands it) runs nothing.
    let from = f.log_len();
    f.drop(&["block.stl"]);
    assert!(f.ran(from).is_empty());
    assert!(
        f.message().contains("without its absolute path"),
        "{}",
        f.message()
    );
}

/// While files are dragged over the window, a hint says what dropping does.
#[test]
fn dragging_files_over_the_window_shows_what_a_drop_does() {
    let mut f = Fixture::new(None);
    f.h.input_mut().hovered_files.push(egui::HoveredFile {
        path: Some(crate::abs!("/w/block.stl").into()),
        mime: String::new(),
    });
    f.h.step();
    // The hint is painted on a layer of its own, above the layout, and runs nothing.
    assert_eq!(
        f.ran(0).len(),
        crate::actions::START.len(),
        "{:?}",
        f.ran(0)
    );
    let shapes = &f.h.output().shapes;
    assert!(
        shapes
            .iter()
            .any(|s| s.clip_rect.width() > 0.0 && format!("{:?}", s.shape).contains("Drop to open")),
        "no hint painted"
    );
}

/// The recent files: newest first, each path once, at most `MAX_RECENT`; stored after every
/// change and read back on the next start.
#[test]
fn the_recent_list_adds_moves_and_trims() {
    let mut r = RecentFiles::default();
    for i in 0..MAX_RECENT + 3 {
        r.add(
            &format!("{}/w/{i}.json", crate::harness::DRIVE),
            FileKind::Job,
        );
    }
    assert_eq!(r.entries().len(), MAX_RECENT);
    assert_eq!(
        r.entries()[0].path,
        format!("{}/w/{}.json", crate::harness::DRIVE, MAX_RECENT + 2)
    );
    r.add(crate::abs!("/w/5.json"), FileKind::Job);
    assert_eq!(r.entries()[0].path, crate::abs!("/w/5.json"));
    assert_eq!(r.entries().len(), MAX_RECENT);
    assert_eq!(
        r.entries()
            .iter()
            .filter(|e| e.path == crate::abs!("/w/5.json"))
            .count(),
        1
    );
    let (back, problems) = RecentFiles::parse(&r.to_bytes());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(back, r);
    assert_eq!(kind_of(crate::abs!("/w/A.STL")), Some(FileKind::Part));
    assert_eq!(kind_of(crate::abs!("/w/a.pcjob.json")), Some(FileKind::Job));
    assert_eq!(kind_of(crate::abs!("/w/a")), None);

    // Read on start, shown on the start screen, a click opens; the list is stored again.
    let mut stored = RecentFiles::default();
    stored.add(crate::abs!("/w/plate.dxf"), FileKind::Part);
    stored.add(JOB, FileKind::Job);
    let mut f = Fixture::new(Some(&stored.to_bytes()));
    assert_eq!(f.h.state().recent(), &stored);
    // A recent part without a job starts one; an imported part is recent too, newest first.
    let from = f.log_len();
    f.click(&format!(
        "Recent part: plate.dxf in {}/w",
        crate::harness::DRIVE
    ));
    assert_eq!(f.ran(from), ["part.import", "job.new", "job.edit"]);
    f.dialog.pick(crate::abs!("/w/block.stl"));
    f.click("Geometry");
    f.click("Import part…");
    assert_eq!(
        paths(&f.stored()),
        [
            crate::abs!("/w/block.stl"),
            crate::abs!("/w/plate.dxf"),
            JOB
        ]
    );
    // The Job tab's menu opens a recent job.
    f.click("Job");
    f.click("Open recent");
    let from = f.log_len();
    f.click(&format!(
        "Recent job: job.json in {}/w/07",
        crate::harness::DRIVE
    ));
    assert!(f.ran(from).is_empty());
    f.click(crate::basics::DONT_SAVE);
    assert_eq!(f.ran(from), ["job.open"]);
    assert_eq!(
        paths(&f.stored()),
        [
            JOB,
            crate::abs!("/w/block.stl"),
            crate::abs!("/w/plate.dxf")
        ]
    );
}

/// A corrupt recent files list never panics: what cannot be read is a start-up notice (the
/// Messages tab) and the list starts with what could be.
#[test]
fn a_corrupt_recent_list_is_reported_not_fatal() {
    for (bytes, expect) in [
        (b"{not json".to_vec(), "not valid JSON"),
        (b"[1, 2]".to_vec(), "not a pathcraft.recent/1 list"),
        (
            br#"{"schema": "pathcraft.recent/1", "files": 3}"#.to_vec(),
            "no `files` array",
        ),
        (vec![b' '; MAX_RECENT_BYTES + 1], "larger than"),
        (vec![0xff, 0xfe, 0x00], "not valid JSON"),
    ] {
        let mut f = Fixture::new(Some(&bytes));
        assert!(f.h.state().recent().entries().is_empty());
        let n = f.h.state().notices();
        assert!(n.iter().any(|n| n.contains(expect)), "{expect}: {n:?}");
        // A start-up warning of the Messages tab.
        assert!(
            f.h.state()
                .messages()
                .current()
                .iter()
                .any(|m| m.scope == Scope::Start
                    && m.code == code::START_UP
                    && m.text.contains(expect)),
            "{expect}: {}",
            f.message()
        );
        f.click("Messages");
        crate::harness::open_message_details(&mut f.h);
        assert!(f.h.get_all_by_label_contains(expect).count() > 0);
    }
    // Bad entries are left out, the good ones kept.
    let mixed = json!({
        "schema": "pathcraft.recent/1",
        "files": [
            { "path": JOB, "kind": "job" },
            { "path": "relative.json", "kind": "job" },
            { "path": crate::abs!("/w/x.stl"), "kind": "mesh" },
            { "path": JOB, "kind": "job" },
            42,
            { "path": crate::abs!("/w/plate.dxf"), "kind": "part" },
        ]
    });
    let f = Fixture::new(Some(mixed.to_string().as_bytes()));
    assert_eq!(
        paths(f.h.state().recent()),
        [JOB, crate::abs!("/w/plate.dxf")]
    );
    assert!(
        f.h.state()
            .notices()
            .iter()
            .any(|n| n.contains("4 entries of the recent files list were left out")),
        "{:?}",
        f.h.state().notices()
    );
    // More than MAX_RECENT entries: the rest is left out.
    let many: Vec<_> = (0..MAX_RECENT + 2)
        .map(|i| json!({ "path": format!("{}/w/{i}.json", crate::harness::DRIVE), "kind": "job" }))
        .collect();
    let f = Fixture::new(Some(
        json!({ "schema": "pathcraft.recent/1", "files": many })
            .to_string()
            .as_bytes(),
    ));
    assert_eq!(f.h.state().recent().entries().len(), MAX_RECENT);
}

/// A recent file that is gone is shown as missing and cannot be clicked; a store that cannot
/// be written is a warning, the action itself done.
#[test]
fn missing_recent_files_are_shown_and_store_failures_said() {
    let mut stored = RecentFiles::default();
    stored.add(crate::abs!("/w/gone.json"), FileKind::Job);
    stored.add(JOB, FileKind::Job);
    let mut f = Fixture::new(Some(&stored.to_bytes()));
    let gone_label = format!("Recent job: gone.json in {}/w", crate::harness::DRIVE);
    let gone = f.h.get_by_label(&gone_label);
    assert!(gone.accesskit_node().is_disabled());
    f.h.get_by_label("missing");
    assert!(
        !f.h.get_by_label(&format!(
            "Recent job: job.json in {}/w/07",
            crate::harness::DRIVE
        ))
        .accesskit_node()
        .is_disabled()
    );
    // Clear recent files empties the list and the store.
    f.click("Clear recent files");
    assert!(f.h.state().recent().entries().is_empty());
    assert!(f.stored().entries().is_empty());
    f.h.get_by_label("Nothing opened yet.");
    // The store fails: the job opens, a warning says the list was not saved.
    *f.settings.fail.borrow_mut() = Some("disk full".into());
    f.click("Example: 07-pocket-rect");
    assert!(f.h.state().job().is_some());
    assert_eq!(f.errors(), 0, "{}", f.message());
    assert!(
        f.message()
            .contains("recent_not_saved: the recent files list cannot be saved: disk full"),
        "{}",
        f.message()
    );
}

/// The start screen shows while no job is open: New, Open, Import, the recent files and the
/// examples; it goes once a job is open. Without a dialog its dialog buttons say why they are
/// off, and without examples it says where to find them.
#[test]
fn the_start_screen_shows_without_a_job() {
    let mut f = Fixture::new(None);
    for label in [
        "Start a new job",
        "Open a job…",
        "Import a part…",
        "Recent files",
        "Nothing opened yet.",
        "Example: 07-pocket-rect",
    ] {
        f.h.get_by_label(label);
    }
    let from = f.log_len();
    f.click("Start a new job");
    assert_eq!(f.ran(from), ["job.new"]);
    assert!(f.h.query_by_label("Start a new job").is_none());
    assert!(f.h.query_by_label("Example: 07-pocket-rect").is_none());

    // A part from the start screen starts a job named after it.
    let mut f = Fixture::new(None);
    f.dialog.pick(crate::abs!("/w/plate.dxf"));
    let from = f.log_len();
    f.click("Import a part…");
    assert_eq!(f.ran(from), ["part.import", "job.new", "job.edit"]);
    assert_eq!(f.h.state().job().unwrap()["meta"]["name"], "plate");

    // No dialog, no settings, no examples.
    let shell = Shell::new(Box::new(EngineDispatch::over(
        Box::new(SharedHost::default()),
        library(),
    )))
    .with_examples(
        Vec::new(),
        Some("No examples: set PATHCRAFT_EXAMPLES".into()),
    );
    let h = harness_sized(shell, TALL);
    assert!(h.get_by_label("Open a job…").accesskit_node().is_disabled());
    assert!(h.get_by_label("Open…").accesskit_node().is_disabled());
    assert!(
        !h.get_by_label("Start a new job")
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_label("No examples: set PATHCRAFT_EXAMPLES");
    h.get_by_label("Recent files are not kept here (no settings store).");
    assert!(h.get_by_label("Open recent").accesskit_node().is_disabled());
}

/// One drop takes at most `MAX_DROPPED` files; the rest are said, as is a file without an
/// extension.
#[test]
fn a_drop_is_bounded() {
    use crate::files::MAX_DROPPED;
    let mut f = Fixture::new(None);
    let names: Vec<String> = (0..MAX_DROPPED + 8)
        .map(|i| format!("{}/w/{i}.txt", crate::harness::DRIVE))
        .collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let from = f.log_len();
    f.drop(&refs);
    assert!(f.ran(from).is_empty());
    let m = f.h.state().messages().current();
    assert_eq!(m.len(), MAX_DROPPED + 1);
    assert!(m.iter().all(|m| m.severity == Severity::Error));
    assert_eq!(m[0].code, code::DROP_LEFT_OUT);
    assert!(
        m[0].text
            .starts_with(&format!("8 of the {} dropped files", MAX_DROPPED + 8)),
        "{}",
        m[0].text
    );
    assert!(m[1..].iter().all(|m| m.code == code::UNKNOWN_FILE_TYPE));
    f.drop(&[crate::abs!("/w/README")]);
    assert!(
        f.message()
            .contains(crate::abs!("/w/README: a file without an extension")),
        "{}",
        f.message()
    );
}

/// Files on the app's command line (the installers' file type, M5.29) are opened on the first
/// frame as a drop: the job file opens and becomes a recent file, a path that cannot be used is
/// said with why.
#[test]
fn files_given_at_start_open_as_a_drop() {
    // As the app says it (the lossy name's U+FFFD left out: the test fonts have no glyph).
    let bad = crate::abs!("/w/bad.json: the path is not valid text").to_owned();
    let mut f = Fixture::opening(None, &[], vec![Ok(JOB.to_owned()), Err(bad)]);
    f.h.run();
    // The start-up reads, then the job.
    let ran = f.ran(0);
    assert_eq!(ran.last().map(String::as_str), Some("job.open"), "{ran:?}");
    assert_eq!(ran.iter().filter(|id| *id == "job.open").count(), 1);
    let open =
        f.h.state()
            .log()
            .iter()
            .find(|r| r.id == "job.open")
            .unwrap();
    assert_eq!(open.params["path"], JOB);
    assert!(f.h.state().job().is_some());
    assert_eq!(paths(&f.stored()), [JOB]);
    let m = f.h.state().messages().current();
    assert!(
        m.iter()
            .any(|m| m.code == code::DROPPED_PATH_UNUSABLE && m.text.contains("not valid text")),
        "{}",
        f.message()
    );
    // Nothing is opened again on later frames.
    let from = f.log_len();
    f.h.run();
    assert!(!f.ran(from).contains(&"job.open".to_owned()));
}

/// Where the native dialog fails, the path prompt opens with the dialog's title and starting
/// place, and the typed path goes on as the dialog's would have (M2l.14): open, import, save
/// as and export; a path that is not absolute is refused in the prompt.
#[test]
fn a_failed_dialog_opens_the_path_prompt() {
    use crate::path_prompt::PATH_CANCEL;
    use crate::path_prompt::PATH_FIELD;
    use crate::path_prompt::PATH_OK;
    let mut f = Fixture::new(None);
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Open…");
    f.h.get_by_label("Open a job");
    assert!(
        f.message().contains("type the path instead"),
        "{}",
        f.message()
    );
    // Not absolute: refused in the prompt, which stays open.
    Script::new(&mut f.h).type_into(PATH_FIELD, "07/job.json");
    f.click(PATH_OK);
    assert!(f.ran(from).is_empty());
    f.h.get_by_label_contains("is not a full path");
    Script::new(&mut f.h).type_into(PATH_FIELD, JOB);
    f.click(PATH_OK);
    assert_eq!(f.ran(from), ["job.open"]);
    assert!(f.h.state().files.path_prompt.is_none());
    assert_eq!(paths(&f.stored()), [JOB]);

    // Import part…: filled with the folder it would have started in.
    f.click("Geometry");
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Import part…");
    let prompt = f.h.state().files.path_prompt.clone().unwrap();
    assert_eq!(prompt.title, "Import a part");
    assert!(
        prompt.text.starts_with(crate::abs!("/w/07")),
        "{}",
        prompt.text
    );
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/block.stl"));
    f.click(PATH_OK);
    assert_eq!(f.ran(from), ["part.import", "job.edit"]);
    f.click("Job");

    // Save as…: filled with the folder and the suggested name; `.pcjob.json` added.
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Save as…");
    let prompt = f.h.state().files.path_prompt.clone().unwrap();
    assert!(prompt.text.ends_with("job.json"), "{}", prompt.text);
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/out/copy"));
    f.click(PATH_OK);
    assert_eq!(f.ran(from), ["job.save"]);
    assert!(
        f.files
            .files()
            .contains_key(crate::abs!("/w/out/copy.pcjob.json"))
    );

    // Export G-code…: `.nc` added, exported through job.run.
    let mut f = Fixture::new(None);
    f.click("Example: 07-pocket-rect");
    f.click("Calculate all");
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Export G-code…");
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/out/pocket"));
    f.click(PATH_OK);
    assert_eq!(f.ran(from), ["job.run"]);
    assert!(
        f.files
            .files()
            .contains_key(crate::abs!("/w/out/pocket.nc")),
        "{}",
        f.message()
    );

    // Cancel runs nothing.
    f.click("Geometry");
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Import part…");
    f.click(PATH_CANCEL);
    assert!(f.ran(from).is_empty());
    assert!(f.h.state().files.path_prompt.is_none());
}

/// A save path typed into the path prompt to a file that is there writes nothing until *Replace
/// it*, as the native save dialog asks first; a new path writes at once (M2l.14).
#[test]
fn a_typed_save_path_asks_before_replacing_a_file() {
    use crate::path_prompt::PATH_FIELD;
    use crate::path_prompt::PATH_OK;
    use crate::path_prompt::PATH_REPLACE;
    const OLD: &[u8] = b"old program";
    let mut f = Fixture::with(None, &[(crate::abs!("/w/out/pocket.nc"), OLD)]);
    f.click("Example: 07-pocket-rect");
    f.click("Calculate all");
    // Export G-code…: `pocket` becomes `pocket.nc`, which is there.
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Export G-code…");
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/out/pocket"));
    f.click(PATH_OK);
    assert!(f.ran(from).is_empty());
    assert_eq!(f.files.files()[crate::abs!("/w/out/pocket.nc")], OLD);
    f.h.get_by_label_contains("is there already. Replace it?");
    f.click(PATH_REPLACE);
    assert_eq!(f.ran(from), ["job.run"]);
    assert_ne!(f.files.files()[crate::abs!("/w/out/pocket.nc")], OLD);
    assert!(f.h.state().files.path_prompt.is_none());

    // Save as… over the open job's own file: asked; another path typed asks again, or not.
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Save as…");
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/plate.dxf.json"));
    f.click(PATH_OK);
    // The save names the example's part by its file (M2m.15), which changes the open job, so
    // the shell reads which operations are out of date (`toolpath.plans`, a read).
    let sent = |f: &Fixture, from: usize| -> Vec<String> {
        f.ran(from)
            .into_iter()
            .filter(|id| id != crate::actions::PLANS)
            .collect()
    };
    assert_eq!(sent(&f, from), ["job.save"], "a new path writes at once");
    let from = f.log_len();
    f.dialog.answer(Picked::Failed("no portal".into()));
    f.click("Save as…");
    Script::new(&mut f.h).type_into(PATH_FIELD, JOB);
    f.click(PATH_OK);
    assert!(f.ran(from).is_empty());
    assert_eq!(f.files.files()[JOB], POCKET_JOB);
    // Editing the path drops the question: the new one is asked about afresh.
    Script::new(&mut f.h).type_into(PATH_FIELD, crate::abs!("/w/plate.dxf.json"));
    assert!(f.h.query_by_label(PATH_REPLACE).is_none());
    f.click(PATH_OK);
    assert!(f.ran(from).is_empty());
    f.click(PATH_REPLACE);
    assert_eq!(sent(&f, from), ["job.save"]);
    assert_eq!(
        f.h.state().log()[from].params,
        json!({ "path": crate::abs!("/w/plate.dxf.json") })
    );
}

/// A typed path that names a folder is refused in the prompt, never given an extension: a
/// trailing separator would make a hidden `.pcjob.json` inside it, a folder that is there a
/// sibling file (review of #205).
#[test]
fn a_typed_folder_is_refused_in_the_path_prompt() {
    use crate::path_prompt::PATH_FIELD;
    use crate::path_prompt::PATH_OK;
    let mut f = Fixture::new(None);
    f.click("Example: 07-pocket-rect");
    for (typed, kind) in [
        (crate::abs!("/w/out/"), "save"),
        (crate::abs!("/w/07"), "save"),
        (crate::abs!("/w/07"), "open"),
    ] {
        let from = f.log_len();
        f.dialog.answer(Picked::Failed("no portal".into()));
        f.click(if kind == "save" {
            "Save as…"
        } else {
            "Open…"
        });
        Script::new(&mut f.h).type_into(PATH_FIELD, typed);
        f.click(PATH_OK);
        assert!(f.ran(from).is_empty(), "{typed}");
        f.h.get_by_label_contains("is a folder");
        assert!(f.h.state().files.path_prompt.is_some());
        f.click(crate::path_prompt::PATH_CANCEL);
    }
    let files = f.files.files();
    assert!(
        !files.keys().any(|k| k.ends_with(".pcjob.json")),
        "{:?}",
        files.keys()
    );
}

/// The start screen groups the examples under their kind's heading, gives each the first
/// clause of its notes and says how to set `PATHCRAFT_FONTS_DIR` for one whose font is not
/// there (M2l.1, D153).
#[test]
fn the_start_screen_groups_the_examples_and_names_a_missing_font() {
    let example = |name: &str, group: &str, notes: &str, fonts: &[&str]| Example {
        name: name.into(),
        job: format!("/e/{name}/job.json"),
        notes: notes.into(),
        group: group.into(),
        missing_fonts: fonts.iter().map(|f| (*f).to_owned()).collect(),
    };
    let shell = Shell::new(Box::new(EngineDispatch::over(
        Box::new(SharedHost::default()),
        library(),
    )))
    .with_examples(
        vec![
            example("01-block", "Faces", "A block faced 1 mm. More.", &[]),
            example("07-pocket", "Faces", "A pocket: in two levels.", &[]),
            example("36-text", "Engraving", "A line of text", &["lines"]),
        ],
        None,
    );
    let h = harness_sized(shell, TALL);
    for label in [
        "Faces",
        "Engraving",
        "Example: 01-block",
        "A block faced 1 mm",
        "A pocket",
        "A line of text",
        &crate::files::font_needed("lines"),
    ] {
        h.get_by_label(label);
    }
    assert_eq!(h.get_all_by_label("Faces").count(), 1);
    assert!(crate::files::font_needed("lines").contains("PATHCRAFT_FONTS_DIR"));
}

#[test]
fn an_examples_summary_is_the_first_clause_of_its_notes() {
    use crate::files::notes_summary;
    assert_eq!(notes_summary("A 0.5 mm cut: deep. Then"), "A 0.5 mm cut");
    assert_eq!(notes_summary("One. Two: three"), "One");
    assert_eq!(notes_summary("Only this."), "Only this");
    assert_eq!(notes_summary(""), "");
}
