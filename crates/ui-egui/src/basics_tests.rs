//! M2b.14: the keyboard shortcuts (through the harness's key events), the unsaved edits prompt
//! on every path that would replace a job, undo and redo that name their step, and the window
//! title.

use crate::Selection;
use crate::Shell;
use crate::basics::CANCEL;
use crate::basics::DONT_SAVE;
use crate::basics::Replace;
use crate::basics::SAVE_CHANGES;
use crate::files::FileKind;
use crate::files::RECENT_NAME;
use crate::files::RecentFiles;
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
use crate::view3d::ViewState;
use crate::view3d::camera::StandardView;
use egui::Key;
use egui::Modifiers;
use egui::ViewportCommand;
use serde_json::Value;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/job.json");
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const PART: &str = crate::abs!("/w/plate.dxf");
const JOB: &str = crate::abs!("/w/07/job.json");

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

/// The shell over the engine with the corpus files, a fake dialog and a settings store whose
/// recent files list holds the pocket job.
struct Fx {
    h: Harness<'static, Shell>,
    dialog: FakeDialog,
    files: SharedHost,
}

impl Fx {
    fn new() -> Fx {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
            (PART, POCKET_DXF),
            (crate::abs!("/w/block.stl"), BLOCK_STL),
        ]);
        let dialog = FakeDialog::default();
        let settings = MemSettings::over(&files);
        let mut recent = RecentFiles::default();
        recent.add(JOB, FileKind::Job);
        settings
            .store
            .borrow_mut()
            .insert(RECENT_NAME.into(), recent.to_bytes());
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine))
            .with_dialog(Box::new(dialog.clone()))
            .with_settings(Box::new(settings));
        Fx {
            h: harness_sized(shell, TALL),
            dialog,
            files,
        }
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    fn type_into(&mut self, label: &str, text: &str) {
        Script::new(&mut self.h).type_into(label, text);
    }

    /// Clicks the button labelled `label` while its tooltip (which repeats the label) shows.
    fn press(&mut self, label: &str) {
        let role = egui::accesskit::Role::Button;
        self.h.get_by_role_and_label(role, label).click();
        self.h.run();
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        Script::new(&mut self.h).key("key", modifiers, key);
    }

    fn shell(&self) -> &Shell {
        self.h.state()
    }

    fn log_len(&self) -> usize {
        self.shell().log().len()
    }

    /// The commands run since `from`, without the reads.
    fn ran(&self, from: usize) -> Vec<String> {
        self.calls(from).into_iter().map(|(id, _)| id).collect()
    }

    /// The commands run since `from` with their params, without the reads.
    fn calls(&self, from: usize) -> Vec<(String, Value)> {
        self.shell().log()[from..]
            .iter()
            .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
            .map(|r| (r.id.clone(), r.params.clone()))
            .collect()
    }

    fn modified(&self) -> bool {
        self.shell()
            .window_title()
            .contains(crate::basics::UNSAVED_MARK)
    }

    /// The pocket job (corpus 07) built through the UI: unsaved, without a file.
    fn pocket(&mut self) {
        let mut s = Script::new(&mut self.h);
        crate::harness::build_pocket_job(&mut s, PART).unwrap();
    }

    /// The corpus pocket job opened from its file, its clearance changed: unsaved edits of a
    /// job with a file.
    fn edited_job(&mut self) {
        self.dialog.pick(JOB);
        self.click("Open…");
        assert!(!self.modified(), "{:?}", self.shell().problem_lines());
        self.click("Clearance of top");
        self.type_into("Safe Z (mm)", "30");
        self.click(crate::editors::APPLY_PROPERTIES);
        assert!(self.modified(), "{:?}", self.shell().problem_lines());
    }

    /// The commands of the last frame's viewport output.
    fn viewport_commands(&self) -> Vec<ViewportCommand> {
        self.h
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    }
}

/// Ctrl+S, Ctrl+Shift+S, Ctrl+O, Ctrl+N, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z run what their
/// buttons run.
#[test]
fn ctrl_shortcuts_run_the_file_and_history_actions() {
    let mut f = Fx::new();
    f.pocket();
    // Ctrl+S on a job without a file: Save as…, through the dialog.
    f.dialog.pick(crate::abs!("/w/a.json"));
    let from = f.log_len();
    f.key(CTRL, Key::S);
    assert_eq!(
        f.calls(from),
        [(
            "job.save".into(),
            json!({ "path": crate::abs!("/w/a.json") })
        )]
    );
    assert!(!f.modified());
    // Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z: undo and redo, each naming its step.
    let from = f.log_len();
    f.key(CTRL, Key::Z);
    assert_eq!(f.ran(from), ["job.undo"]);
    assert_eq!(f.shell().history_note(), Some("Undid: add pocket"));
    assert!(f.modified());
    let from = f.log_len();
    f.key(CTRL, Key::Y);
    assert_eq!(f.ran(from), ["job.redo"]);
    assert_eq!(f.shell().history_note(), Some("Redid: add pocket"));
    f.key(CTRL, Key::Z);
    let from = f.log_len();
    f.key(CTRL_SHIFT, Key::Z);
    assert_eq!(f.ran(from), ["job.redo"]);
    // Nothing to redo: nothing runs, as the disabled button.
    let from = f.log_len();
    f.key(CTRL, Key::Y);
    assert!(f.ran(from).is_empty());
    // Ctrl+S on a job with a file: Save.
    let from = f.log_len();
    f.key(CTRL, Key::S);
    assert_eq!(f.calls(from), [("job.save".into(), json!({}))]);
    // Ctrl+Shift+S: Save as…
    f.dialog.pick(crate::abs!("/w/b.json"));
    let from = f.log_len();
    f.key(CTRL_SHIFT, Key::S);
    assert_eq!(
        f.calls(from),
        [(
            "job.save".into(),
            json!({ "path": crate::abs!("/w/b.json") })
        )]
    );
    assert!(f.files.files().contains_key(crate::abs!("/w/b.json")));
    // Ctrl+O: Open…, through the dialog; nothing is unsaved, so it opens at once.
    f.dialog.pick(JOB);
    let from = f.log_len();
    f.key(CTRL, Key::O);
    assert_eq!(
        f.calls(from),
        [("job.open".into(), json!({ "path": JOB, "discard": false }))]
    );
    // Ctrl+N: New job.
    let from = f.log_len();
    f.key(CTRL, Key::N);
    assert_eq!(f.ran(from), ["job.new"]);
    // A new job has never been saved: Ctrl+N again asks; Escape cancels.
    let from = f.log_len();
    f.key(CTRL, Key::N);
    assert_eq!(f.shell().unsaved_prompt(), Some(&Replace::NewJob));
    // No shortcut fires while the prompt is open.
    f.key(CTRL, Key::O);
    assert_eq!(f.shell().unsaved_prompt(), Some(&Replace::NewJob));
    f.key(Modifiers::NONE, Key::Escape);
    assert_eq!(f.shell().unsaved_prompt(), None);
    assert!(f.ran(from).is_empty());
    // The dialogs of Ctrl+S, Ctrl+Shift+S and Ctrl+O; none while the prompt was open.
    assert_eq!(f.dialog.asked.borrow().len(), 3);
}

/// Delete removes the node selected in the job tree (M2b.17) with the command and params its
/// button sends; F fits the view, 1–4 are the standard views, Space plays and pauses.
#[test]
fn delete_view_and_playback_keys_run_their_buttons() {
    let mut f = Fx::new();
    f.pocket();
    // Each removal: the button's commands, then the key's with the same selection, each
    // undone when it changed the job.
    let removes = |f: &mut Fx, select: &[&str], button: &str| -> Vec<(String, Value)> {
        let job = f.shell().job().cloned();
        for l in select {
            f.click(l);
        }
        let from = f.log_len();
        f.click(button);
        let by_button = f.calls(from);
        if f.shell().job().cloned() != job {
            f.key(CTRL, Key::Z);
        }
        assert_eq!(f.shell().job().cloned(), job, "{button}");
        for l in select {
            f.click(l);
        }
        let from = f.log_len();
        f.key(Modifiers::NONE, Key::Delete);
        assert_eq!(f.calls(from), by_button, "{button}");
        if f.shell().job().cloned() != job {
            f.key(CTRL, Key::Z);
        }
        assert_eq!(f.shell().job().cloned(), job, "{button}");
        by_button
    };
    // A part: the bin on its row (M2f.2).
    let part = removes(&mut f, &["Part plate"], "Remove part plate");
    assert_eq!(part[0].1["summary"], "remove part plate");
    // The pocket: the bin on its row (M2c.7).
    let op = removes(&mut f, &["Operation pocket"], "Remove operation pocket");
    assert_eq!(op, [("op.remove".into(), json!({ "id": "pocket" }))]);
    // A tool of the job: the bin on its row (M2f.2).
    let tool = removes(&mut f, &["Tool flat6"], "Remove tool flat6");
    assert_eq!(tool[0].1["summary"], "remove tool flat6");
    // The setup's node, shown with a second setup (one is quiet, M2c.10): the bin on its row
    // (M2f.2).
    f.click("Job");
    f.click("Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut f.h), "flip", [10, 10, 10]);
    f.click("Add the setup");
    let setup = removes(&mut f, &["Setup top"], "Remove setup top");
    assert_eq!(setup[0].1["summary"], "remove setup top");
    // A node Delete removes nothing of: the setup's stock, the machine.
    for node in ["Stock of top", crate::job_tree::MACHINE] {
        f.click(node);
        let from = f.log_len();
        f.key(Modifiers::NONE, Key::Delete);
        assert!(f.ran(from).is_empty(), "{node}");
    }

    // The views: each key as its button, which runs nothing, with the pointer over the view
    // (M2m.15).
    assert!(matches!(f.shell().view().state(), ViewState::Ready(_)));
    let canvas = f.shell().view().canvas().unwrap();
    f.h.hover_at(canvas.center());
    f.h.run();
    for (key, v) in [
        (Key::Num1, StandardView::Top),
        (Key::Num2, StandardView::Front),
        (Key::Num3, StandardView::Right),
        (Key::Num4, StandardView::Iso),
    ] {
        f.h.state_mut().view_mut().camera_mut().yaw = 1.0;
        let from = f.log_len();
        f.key(Modifiers::NONE, key);
        let mut want = *f.shell().view().camera();
        want.set_view(v);
        let got = f.shell().view().camera();
        assert_eq!((got.yaw, got.pitch), (want.yaw, want.pitch), "{v:?}");
        assert!(f.ran(from).is_empty());
    }
    f.h.state_mut().view_mut().camera_mut().half_height = 1.0e6;
    f.key(Modifiers::NONE, Key::F);
    assert!(f.shell().view().camera().half_height < 1.0e5);

    // Space: the ribbon's Play back (sim.stock), then play and pause.
    f.click("Calculate all");
    let from = f.log_len();
    f.key(Modifiers::NONE, Key::Space);
    assert_eq!(f.ran(from), ["sim.stock"]);
    let playing = |f: &Fx| f.shell().view().playback().map(|p| p.player.playing());
    assert_eq!(playing(&f), Some(false));
    f.h.key_press(Key::Space);
    f.h.run_steps(2);
    assert_eq!(playing(&f), Some(true));
    f.h.key_press(Key::Space);
    f.h.run_steps(2);
    assert_eq!(playing(&f), Some(false));
}

/// While a text field has focus only Ctrl+N/O/S/Shift+S and Enter fire: Delete, F, the digits,
/// Space, Ctrl+Z and Ctrl+Y are the field's. Enter applies the editor of the field, and only
/// in an editor.
#[test]
fn shortcuts_do_not_fire_while_typing_except_enter_and_save() {
    let mut f = Fx::new();
    f.pocket();
    f.click("Calculate all");
    f.type_into("Cut feed (mm/min)", "1100");
    assert!(f.h.ctx.text_edit_focused());
    f.h.state_mut().view_mut().camera_mut().yaw = 1.0;
    let from = f.log_len();
    for (m, k) in [
        (Modifiers::NONE, Key::Delete),
        (Modifiers::NONE, Key::F),
        (Modifiers::NONE, Key::Num1),
        (Modifiers::NONE, Key::Space),
        (CTRL, Key::Z),
        (CTRL, Key::Y),
    ] {
        f.key(m, k);
        assert!(f.h.ctx.text_edit_focused(), "{k:?} took the focus");
    }
    assert!(f.ran(from).is_empty(), "{:?}", f.ran(from));
    assert_eq!(f.shell().view().camera().yaw, 1.0);
    assert!(f.shell().view().playback().is_none());
    assert_eq!(f.shell().selection(), &Selection::Op("pocket".into()));
    // Ctrl+S saves while typing (the job as it is, not the field's text).
    f.dialog.pick(crate::abs!("/w/a.json"));
    let from = f.log_len();
    f.key(CTRL, Key::S);
    assert_eq!(f.ran(from), ["job.save"]);
    // Enter applies the operation editor the field is in, as Apply operation does.
    f.type_into("Cut feed (mm/min)", "1100");
    let from = f.log_len();
    f.key(Modifiers::NONE, Key::Enter);
    let calls = f.calls(from);
    assert_eq!(f.ran(from), ["job.validate", "op.update"]);
    assert_eq!(calls[1].1["changes"]["feeds"]["cut"], 1100.0);
    assert!(!f.h.ctx.text_edit_focused());
    // Enter in the setup editor applies it; in a tool's, the tool.
    f.click("Clearance of top");
    f.type_into("Safe Z (mm)", "30");
    let from = f.log_len();
    f.key(Modifiers::NONE, Key::Enter);
    assert_eq!(f.ran(from), ["job.validate", "job.edit"]);
    f.click("Tool flat6");
    f.type_into("Tool description", "6 mm flat end mill");
    let from = f.log_len();
    f.key(Modifiers::NONE, Key::Enter);
    assert_eq!(f.ran(from), ["job.validate", "job.edit"]);
}

/// The ways a job is replaced.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Path {
    NewJob,
    CtrlN,
    OpenDialog,
    CtrlO,
    Recent,
    Drop,
    CloseJob,
    CtrlW,
    Close,
}

impl Path {
    const ALL: [Path; 9] = [
        Path::NewJob,
        Path::CtrlN,
        Path::OpenDialog,
        Path::CtrlO,
        Path::Recent,
        Path::Drop,
        Path::CloseJob,
        Path::CtrlW,
        Path::Close,
    ];

    /// Does it; the prompt opens.
    fn go(self, f: &mut Fx) {
        match self {
            Path::NewJob => {
                f.click("Job");
                f.click("New job");
            }
            Path::CtrlN => f.key(CTRL, Key::N),
            Path::OpenDialog => {
                f.dialog.pick(JOB);
                f.click("Job");
                f.click("Open…");
            }
            Path::CtrlO => {
                f.dialog.pick(JOB);
                f.key(CTRL, Key::O);
            }
            Path::Recent => {
                f.click("Job");
                f.click("Open recent");
                f.click(&format!(
                    "Recent job: job.json in {}/w/07",
                    crate::harness::DRIVE
                ));
            }
            Path::Drop => {
                Script::new(&mut f.h).drop_files("drop", &[JOB, crate::abs!("/w/block.stl")]);
            }
            Path::CloseJob => {
                f.click("Job");
                f.click(crate::ribbon::CLOSE_JOB);
            }
            Path::CtrlW => f.key(CTRL, Key::W),
            Path::Close => {
                let input = f.h.input_mut();
                if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
                    v.events.push(egui::ViewportEvent::Close);
                }
                f.h.step();
                assert!(
                    f.viewport_commands()
                        .contains(&ViewportCommand::CancelClose),
                    "the close was not cancelled"
                );
                f.h.run();
            }
        }
    }

    /// What it runs once the prompt let it.
    fn commands(self) -> &'static [&'static str] {
        match self {
            Path::NewJob | Path::CtrlN => &["job.new"],
            Path::Drop => &["job.open", "part.import", "job.edit"],
            Path::CloseJob | Path::CtrlW => &["job.close"],
            Path::Close => &[],
            _ => &["job.open"],
        }
    }

    fn replace(self) -> Replace {
        match self {
            Path::NewJob | Path::CtrlN => Replace::NewJob,
            Path::Drop => {
                Replace::Drop(vec![Ok(JOB.into()), Ok(crate::abs!("/w/block.stl").into())])
            }
            Path::CloseJob | Path::CtrlW => Replace::CloseJob,
            Path::Close => Replace::Close,
            _ => Replace::Open(JOB.into()),
        }
    }
}

/// Every path that would replace unsaved edits asks first; Save changes saves, then goes on;
/// Don't save goes on with `discard: true`; Cancel runs nothing. Closing the window is
/// cancelled until the prompt is answered, and then closed.
#[test]
fn the_prompt_asks_before_unsaved_edits_are_replaced() {
    for path in Path::ALL {
        for answer in [SAVE_CHANGES, DONT_SAVE, CANCEL] {
            let at = format!("{path:?}, {answer}");
            let mut f = Fx::new();
            f.edited_job();
            let before = f.files.files()[JOB].clone();
            let from = f.log_len();
            path.go(&mut f);
            assert_eq!(f.shell().unsaved_prompt(), Some(&path.replace()), "{at}");
            assert!(f.ran(from).is_empty(), "{at}: {:?}", f.ran(from));
            f.h.get_by_label("Save the changes to job.json?");
            // The click and the frame it runs in, whose output has the close.
            f.h.get_by_label(answer).click();
            f.h.step();
            let closed = f.viewport_commands().contains(&ViewportCommand::Close);
            f.h.run();
            assert_eq!(f.shell().unsaved_prompt(), None, "{at}");
            let calls = f.calls(from);
            let ids: Vec<&str> = calls.iter().map(|(id, _)| id.as_str()).collect();
            let saved = f.files.files()[JOB] != before;
            match answer {
                SAVE_CHANGES => {
                    let mut want = vec!["job.save"];
                    want.extend(path.commands());
                    assert_eq!(ids, want, "{at}");
                    assert_eq!(calls[0].1, json!({}), "{at}");
                    if let Some((_, p)) = calls.get(1) {
                        assert_ne!(p["discard"], true, "{at}");
                    }
                    assert!(saved, "{at}");
                    assert_eq!(closed, path == Path::Close, "{at}");
                }
                DONT_SAVE => {
                    assert_eq!(ids, path.commands(), "{at}");
                    if let Some((_, p)) = calls.first() {
                        assert_eq!(p["discard"], true, "{at}");
                    }
                    assert!(!saved, "{at}");
                    assert_eq!(closed, path == Path::Close, "{at}");
                }
                _ => {
                    assert!(ids.is_empty(), "{at}: {ids:?}");
                    assert!(!saved && !closed, "{at}");
                    assert!(f.modified(), "{at}");
                }
            }
            // The job closed: none open, the start screen.
            if answer != CANCEL && matches!(path, Path::CloseJob | Path::CtrlW) {
                assert!(f.shell().job().is_none(), "{at}");
                f.h.get_by_label("Start a new job");
            }
            // The job file opened again, as it is on disk.
            let opened = matches!(path, Path::OpenDialog | Path::CtrlO | Path::Recent);
            if answer != CANCEL && opened {
                assert!(!f.modified(), "{at}");
            }
            // After a close was agreed to, the next close request is not cancelled.
            if path == Path::Close && answer != CANCEL {
                let input = f.h.input_mut();
                if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
                    v.events.push(egui::ViewportEvent::Close);
                }
                f.h.step();
                assert!(
                    !f.viewport_commands()
                        .contains(&ViewportCommand::CancelClose),
                    "{at}"
                );
            }
        }
    }
}

/// *Close job* (the ribbon's button and Ctrl+W) closes a saved job at once: `job.close`, no
/// job open, the start screen, the window's title PathCraft alone. Without a job the button
/// waits and Ctrl+W runs nothing.
#[test]
fn close_job_leaves_the_start_screen() {
    let mut f = Fx::new();
    f.dialog.pick(JOB);
    f.click("Open…");
    assert!(f.shell().job().is_some());
    f.click("Job");
    let from = f.log_len();
    f.click(crate::ribbon::CLOSE_JOB);
    assert_eq!(f.shell().unsaved_prompt(), None);
    assert_eq!(
        f.calls(from),
        [("job.close".into(), json!({ "discard": false }))]
    );
    assert!(f.shell().job().is_none());
    assert_eq!(f.shell().selection(), &Selection::None);
    assert_eq!(f.shell().window_title(), "PathCraft");
    f.h.get_by_label("Start a new job");
    f.click("Job");
    assert!(
        f.h.get_by_label(crate::ribbon::CLOSE_JOB)
            .accesskit_node()
            .is_disabled()
    );
    let from = f.log_len();
    f.key(CTRL, Key::W);
    assert!(f.ran(from).is_empty());
    // Opened again by Ctrl+O, closed by Ctrl+W.
    f.dialog.pick(JOB);
    f.key(CTRL, Key::O);
    assert!(f.shell().job().is_some());
    let from = f.log_len();
    f.key(CTRL, Key::W);
    assert_eq!(f.ran(from), ["job.close"]);
    assert!(f.shell().job().is_none());
}

/// Without unsaved edits nothing asks: a close is not cancelled, a job opens at once.
#[test]
fn nothing_asks_without_unsaved_edits() {
    let mut f = Fx::new();
    let input = f.h.input_mut();
    if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        v.events.push(egui::ViewportEvent::Close);
    }
    f.h.step();
    assert!(
        !f.viewport_commands()
            .contains(&ViewportCommand::CancelClose)
    );
    f.h.run();
    f.dialog.pick(JOB);
    f.click("Open…");
    f.dialog.pick(JOB);
    f.click("Open…");
    assert_eq!(f.shell().unsaved_prompt(), None);
    assert_eq!(f.ran(0).iter().filter(|id| *id == "job.open").count(), 2);
}

/// Save changes for a job without a file asks where (Save as…); a cancelled dialog stops
/// there with the job as it was.
#[test]
fn save_changes_without_a_file_asks_where() {
    let mut f = Fx::new();
    f.pocket();
    f.click("Job");
    let from = f.log_len();
    f.click("New job");
    f.h.get_by_label("Save the changes to 07-pocket-rect?");
    f.h.get_by_label_contains("The job has no file yet");
    // The dialog is cancelled (no answer queued).
    f.click(SAVE_CHANGES);
    assert!(f.ran(from).is_empty());
    assert_eq!(f.dialog.asked.borrow().len(), 1);
    assert_eq!(f.shell().unsaved_prompt(), None);
    assert!(f.modified());
    // Picked: saved there, then the new job.
    f.click("New job");
    f.dialog.pick(crate::abs!("/w/pocket"));
    f.click(SAVE_CHANGES);
    assert_eq!(f.ran(from), ["job.save", "job.new"]);
    assert!(
        f.files
            .files()
            .contains_key(crate::abs!("/w/pocket.pcjob.json"))
    );
}

/// Undo and redo say what they took back or made again, in a note over the 3D view, with the
/// summary the edit was recorded with; their tooltips name the next step and the keys.
#[test]
fn undo_and_redo_name_their_step() {
    let mut f = Fx::new();
    f.pocket();
    // A facing pass moved before the pocket.
    f.click("Toolpaths");
    f.click("Add facing");
    for (label, text) in [
        ("Operation name", "face"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1200"),
        ("Plunge feed (mm/min)", "300"),
    ] {
        f.type_into(label, text);
    }
    f.click("Add the operation");
    f.key(Modifiers::ALT, Key::ArrowUp);
    f.click("Job");
    f.h.get_by_label("Undo").hover();
    f.h.run();
    f.h.get_by_label("Next: move face");
    f.h.get_by_label("Shortcut: Ctrl+Z");
    f.press("Undo");
    assert_eq!(f.shell().history_note(), Some("Undid: move face"));
    f.h.get_by_label("Undid: move face");
    f.h.get_by_label("Redo").hover();
    f.h.run();
    f.h.get_by_label("Next: move face");
    f.h.get_by_label("Shortcut: Ctrl+Shift+Z or Ctrl+Y");
    f.press("Redo");
    assert_eq!(f.shell().history_note(), Some("Redid: move face"));
    f.key(CTRL, Key::Z);
    f.key(CTRL, Key::Z);
    assert_eq!(f.shell().history_note(), Some("Undid: add face"));
    // The note goes after a few seconds.
    let t = f.h.ctx.input(|i| i.time);
    f.h.input_mut().time = Some(t + crate::basics::NOTE_SECONDS + 1.0);
    f.h.run();
    assert_eq!(f.shell().history_note(), None);
}

/// The ribbon's tooltips name the keys.
#[test]
fn tooltips_name_the_shortcuts() {
    let mut f = Fx::new();
    f.pocket();
    f.click("Job");
    for (label, keys) in [
        ("New job", "Ctrl+N"),
        ("Open…", "Ctrl+O"),
        ("Save as…", "Ctrl+Shift+S"),
    ] {
        f.h.get_by_label(label).hover();
        f.h.run();
        f.h.get_by_label(&format!("Shortcut: {keys}"));
    }
    // Apply shows once the editor holds a change.
    Script::new(&mut f.h).type_into("Cut feed (mm/min)", "1234");
    f.h.get_by_label("Apply operation").hover();
    f.h.run();
    f.h.get_by_label_contains("Shortcut: Enter in one of its fields");
    f.h.get_by_label("Top").hover();
    f.h.run();
    f.h.get_by_label_contains("Shortcut: 1");
    f.h.get_by_label("Iso").hover();
    f.h.run();
    f.h.get_by_label_contains("Shortcut: 4");
}

/// The window title names the job's file (or its name, without one) and marks unsaved edits;
/// it is sent to the window when it changes.
#[test]
fn the_window_title_names_the_job_and_its_unsaved_edits() {
    let mut f = Fx::new();
    assert_eq!(f.shell().sent_title(), Some("PathCraft"));
    f.click("New job");
    f.type_into("Job name", "plate");
    f.click(crate::editors::APPLY_JOB);
    assert_eq!(
        f.shell().sent_title(),
        Some("plate (not saved yet) • — PathCraft")
    );
    f.dialog.pick(crate::abs!("/w/plate.pcjob.json"));
    f.h.get_by_label("Save as…").click();
    f.h.step();
    let title = ViewportCommand::Title("plate.pcjob.json — PathCraft".into());
    assert!(
        f.viewport_commands().contains(&title),
        "{:?}",
        f.viewport_commands()
    );
    f.h.run();
    // Sent once: the frames after send nothing.
    assert!(
        !f.viewport_commands()
            .iter()
            .any(|c| matches!(c, ViewportCommand::Title(_)))
    );
    f.click("Add setup");
    crate::harness::fill_new_setup(&mut Script::new(&mut f.h), "top", [10, 10, 10]);
    f.click(crate::editors::ADD_PROPERTIES);
    assert_eq!(
        f.shell().sent_title(),
        Some("plate.pcjob.json • — PathCraft")
    );
    f.key(CTRL, Key::S);
    assert_eq!(f.shell().sent_title(), Some("plate.pcjob.json — PathCraft"));
}

/// M2m.15: the view's camera keys want the view. A digit or F typed with no field focused and
/// the pointer over the inspector leaves the view as it was; over the canvas they turn it.
#[test]
fn the_views_keys_need_the_pointer_over_the_view() {
    let mut f = Fx::new();
    f.pocket();
    f.click("Operation pocket");
    assert!(f.h.ctx.memory(|m| m.focused()).is_none());
    let inspector = f.h.get_by_label("Cut feed (mm/min)").rect().center();
    f.h.hover_at(inspector);
    f.h.run();
    f.h.state_mut().view_mut().camera_mut().yaw = 1.0;
    f.h.state_mut().view_mut().camera_mut().half_height = 1.0e6;
    for k in [Key::Num1, Key::Num4, Key::F] {
        f.key(Modifiers::NONE, k);
    }
    assert_eq!(f.shell().view().camera().yaw, 1.0);
    assert_eq!(f.shell().view().camera().half_height, 1.0e6);
    let canvas = f.shell().view().canvas().unwrap();
    f.h.hover_at(canvas.center());
    f.h.run();
    f.key(Modifiers::NONE, Key::Num1);
    assert_ne!(f.shell().view().camera().yaw, 1.0);
}
