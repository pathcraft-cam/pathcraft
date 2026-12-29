//! The headless test harness (feature `harness`): the shell inside `egui_kittest`, with no
//! window, no display and no GPU, so UI tests run in CI on every platform.
//!
//! Tests find widgets by their accessibility label (`get_by_label`, from
//! [`egui_kittest::kittest::Queryable`]), click them and run frames. Text is laid out with egui's
//! bundled fonts; labels, layout and state are all there. Screenshot tests need a renderer
//! (egui_kittest's `wgpu` feature) and are not part of this harness.
//!
//! [`Script`] drives the shell as a user does (click, type, choose by label) and records which
//! commands each step ran; [`build_pocket_job`] builds the M1 pocket job (corpus 07) with it
//! from nothing, for the UI tests here and in the CLI's (M2.8: byte-identical G-code).

pub use egui_kittest;
pub use egui_kittest::Harness;
pub use egui_kittest::kittest::NodeT;
pub use egui_kittest::kittest::Queryable;

use crate::Dispatch;
use crate::Selection;
use crate::Shell;
use egui::Key;
use egui::Modifiers;
use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Host;
use pathcraft_engine::Registry;
use serde_json::Value;

/// How many frames, 5 ms apart, a script waits for the engine's thread to answer: 20 s.
const ENGINE_WAIT_FRAMES: usize = 4000;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

/// The machine files of the repository's library.
pub const LIBRARY: [&str; 2] = [
    include_str!("../../../machines/generic-grbl-300x300.json"),
    include_str!("../../../machines/generic-linuxcnc-400x300.json"),
];

/// The window size the harness lays the shell out in, in points.
pub const SIZE: [f32; 2] = [1280.0, 800.0];

/// A tall window, so the long editors need little scrolling.
pub const TALL: [f32; 2] = [1400.0, 1600.0];

/// Whether [`abs!`](crate::abs) writes Windows paths: on Windows.
#[doc(hidden)]
pub const WINDOWS_PATHS: bool = cfg!(windows);

/// The test path literal `$p`, written Unix-style (`"/w/plate.dxf"`), as an absolute path of the
/// platform the test runs on, a `&'static str` that also fits a `const`: unchanged on Unix, on
/// drive `C:` on Windows (`C:/w/plate.dxf`), where a path from the root of the current drive is
/// not absolute and the shell refuses it from a dialog, a drop, the recent list or the
/// preferences. Windows separates with `/` as well as `\`, so the directory and the file name of
/// such a path read the same on both.
/// What [`abs!`](crate::abs) puts before a path, for a path that a test formats.
pub const DRIVE: &str = if WINDOWS_PATHS { "C:" } else { "" };

#[macro_export]
macro_rules! abs {
    ($p:literal) => {
        if $crate::harness::WINDOWS_PATHS {
            concat!("C:", $p)
        } else {
            $p
        }
    };
}

/// Files in memory, for tests that must not touch the file system.
#[derive(Debug, Default, Clone)]
pub struct MemHost {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Host for MemHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("{path}: no such file"))
    }

    fn absent(&self, path: &str) -> bool {
        !self.files.contains_key(path)
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

/// Files in memory that the test can still read after the shell took its dispatch (what an
/// export or a save wrote).
#[derive(Debug, Default, Clone)]
pub struct SharedHost(pub Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl SharedHost {
    pub fn with(files: &[(&str, &[u8])]) -> Self {
        let h = SharedHost::default();
        for (path, bytes) in files {
            h.0.borrow_mut().insert((*path).to_owned(), bytes.to_vec());
        }
        h
    }

    /// Every file, by path.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.0.borrow().clone()
    }
}

impl Host for SharedHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| format!("{path}: no such file"))
    }

    fn absent(&self, path: &str) -> bool {
        !self.0.borrow().contains_key(path)
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

/// A file dialog for tests (M2b.5): it answers from a queue (a path, a cancel, a failure;
/// cancel when the queue is empty) and records what it was asked. The test keeps a clone to
/// queue answers after the shell took its box.
#[derive(Debug, Default, Clone)]
pub struct FakeDialog {
    pub answers: Rc<RefCell<std::collections::VecDeque<crate::files::Picked>>>,
    /// Every request, with `true` for a save dialog.
    pub asked: Rc<RefCell<Vec<(bool, crate::files::DialogRequest)>>>,
    /// Every request of a folder (M2c.4); it answers from the same queue.
    pub folders_asked: Rc<RefCell<Vec<crate::files::DialogRequest>>>,
}

impl FakeDialog {
    /// Queues the next answer.
    pub fn answer(&self, picked: crate::files::Picked) {
        self.answers.borrow_mut().push_back(picked);
    }

    /// Queues a path as the next answer.
    pub fn pick(&self, path: &str) {
        self.answer(crate::files::Picked::Path(path.to_owned()));
    }

    fn next(&mut self, save: bool, request: &crate::files::DialogRequest) -> crate::files::Picked {
        self.asked.borrow_mut().push((save, request.clone()));
        self.answers
            .borrow_mut()
            .pop_front()
            .unwrap_or(crate::files::Picked::Cancelled)
    }
}

impl crate::files::FileDialog for FakeDialog {
    fn open(&mut self, request: &crate::files::DialogRequest) -> crate::files::Picked {
        self.next(false, request)
    }

    fn save(&mut self, request: &crate::files::DialogRequest) -> crate::files::Picked {
        self.next(true, request)
    }

    fn folder(&mut self, request: &crate::files::DialogRequest) -> crate::files::Picked {
        self.folders_asked.borrow_mut().push(request.clone());
        self.answers
            .borrow_mut()
            .pop_front()
            .unwrap_or(crate::files::Picked::Cancelled)
    }
}

/// A file manager for tests (M2b.23): it records every folder it was asked to show, and fails
/// with `fail` when that is set. The test keeps a clone.
#[derive(Debug, Default, Clone)]
pub struct FakeFolders {
    pub shown: Rc<RefCell<Vec<String>>>,
    pub fail: Rc<RefCell<Option<String>>>,
    /// Names whose load fails for now.
    pub unreadable: Rc<RefCell<Vec<String>>>,
    /// Folders of the store that are there without a file in them.
    pub folders: Rc<RefCell<Vec<String>>>,
}

impl crate::files::FileManager for FakeFolders {
    fn show_folder(&mut self, dir: &str) -> Result<(), String> {
        if let Some(e) = self.fail.borrow().clone() {
            return Err(e);
        }
        self.shown.borrow_mut().push(dir.to_owned());
        Ok(())
    }
}

/// The folder [`MemSettings`] says it keeps its files in.
pub const MEM_SETTINGS_FOLDER: &str = "/home/u/.config/pathcraft";

/// A settings store in memory for tests (M2b.5); a file "exists" when `files` has it, so the
/// recent files see what the engine's host sees. `fail` makes every store fail.
#[derive(Debug, Default, Clone)]
pub struct MemSettings {
    pub store: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    pub files: SharedHost,
    pub fail: Rc<RefCell<Option<String>>>,
    /// Names whose load fails for now.
    pub unreadable: Rc<RefCell<Vec<String>>>,
    /// Folders of the store that are there without a file in them.
    pub folders: Rc<RefCell<Vec<String>>>,
}

impl MemSettings {
    /// Over the files of `host`.
    pub fn over(host: &SharedHost) -> Self {
        MemSettings {
            files: host.clone(),
            ..Default::default()
        }
    }
}

impl crate::files::Settings for MemSettings {
    fn load(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        if self.unreadable.borrow().iter().any(|n| n == name) {
            return Err(format!("{name}: permission denied"));
        }
        Ok(self.store.borrow().get(name).cloned())
    }

    fn store(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(e) = self.fail.borrow().clone() {
            return Err(e);
        }
        self.store
            .borrow_mut()
            .insert(name.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        self.files.0.borrow().contains_key(path)
    }

    /// A folder is there when a file is in it.
    fn is_dir(&self, path: &str) -> bool {
        let dir = path.trim_end_matches(['/', '\\']);
        self.files.0.borrow().keys().any(|f| {
            f.len() > dir.len() + 1 && f.starts_with(dir) && f[dir.len()..].starts_with(['/', '\\'])
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if let Some(e) = self.fail.borrow().clone() {
            return Err(e);
        }
        let mut store = self.store.borrow_mut();
        if store.contains_key(to) {
            return Err(format!("{to}: there is a file of that name already"));
        }
        let bytes = store
            .remove(from)
            .ok_or_else(|| format!("{from}: the file is not there"))?;
        store.insert(to.to_owned(), bytes);
        Ok(())
    }

    /// The store's folder in tests.
    fn folder(&self) -> Option<String> {
        Some(MEM_SETTINGS_FOLDER.to_owned())
    }

    /// A folder is there once a file is stored in it, or it is among `folders`.
    fn names(&self, dir: &str) -> Result<Option<Vec<String>>, String> {
        let prefix = format!("{dir}/");
        let names: Vec<String> = self
            .store
            .borrow()
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        if names.is_empty() && !self.folders.borrow().iter().any(|f| f == dir) {
            return Ok(None);
        }
        Ok(Some(names))
    }
}

/// The autosave files in memory (M2i.10), shared by its clones: one PathCraft session's store
/// writes its slot; [`MemAutosave::next_session`] is the store of the next start over the same
/// files, as after a crash. `fail` makes every write fail.
#[derive(Debug, Default, Clone)]
pub struct MemAutosave {
    pub files: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    /// Every snapshot written, oldest first.
    pub writes: Rc<RefCell<Vec<crate::autosave::Snapshot>>>,
    pub fail: Rc<RefCell<Option<String>>>,
    /// The clock, seconds since 1970.
    pub now: Rc<RefCell<u64>>,
    /// This session's file.
    pub slot: String,
    /// Files [`AutosaveStore::left`](crate::autosave::AutosaveStore::left) cannot read, with why.
    pub unreadable: Rc<RefCell<BTreeMap<String, String>>>,
    /// What failed, until the shell asks.
    pub failures: Rc<RefCell<Vec<String>>>,
}

impl MemAutosave {
    pub fn new() -> Self {
        MemAutosave {
            slot: "session-1.json".to_owned(),
            now: Rc::new(RefCell::new(1_800_000_000)),
            ..Default::default()
        }
    }

    /// The store of the next session over the same files (a slot of its own).
    pub fn next_session(&self) -> Self {
        let n = self
            .slot
            .trim_start_matches("session-")
            .trim_end_matches(".json");
        let n: u32 = n.parse().unwrap_or(0) + 1;
        MemAutosave {
            files: Rc::clone(&self.files),
            writes: Rc::new(RefCell::new(Vec::new())),
            fail: Rc::new(RefCell::new(None)),
            now: Rc::clone(&self.now),
            slot: format!("session-{n}.json"),
            unreadable: Rc::clone(&self.unreadable),
            failures: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// This session's file, if it is there.
    pub fn own(&self) -> Option<Vec<u8>> {
        self.files.borrow().get(&self.slot).cloned()
    }
}

impl crate::autosave::AutosaveStore for MemAutosave {
    fn left(&mut self) -> Vec<crate::autosave::Left> {
        let unreadable = self.unreadable.borrow();
        self.files
            .borrow()
            .iter()
            .filter(|(id, _)| **id != self.slot && id.ends_with(".json"))
            .map(|(id, b)| crate::autosave::Left {
                id: id.clone(),
                bytes: match unreadable.get(id) {
                    Some(e) => Err(e.clone()),
                    None => Ok(b.clone()),
                },
            })
            .collect()
    }

    fn write(&mut self, snapshot: crate::autosave::Snapshot) {
        if let Some(e) = self.fail.borrow().clone() {
            self.failures.borrow_mut().push(e);
            return;
        }
        let bytes = snapshot.to_bytes(*self.now.borrow()).unwrap_or_default();
        self.files.borrow_mut().insert(self.slot.clone(), bytes);
        self.writes.borrow_mut().push(snapshot);
    }

    fn remove(&mut self) {
        self.files.borrow_mut().remove(&self.slot);
    }

    fn discard(&mut self, id: &str) {
        self.files.borrow_mut().remove(id);
    }

    fn set_aside(&mut self, id: &str) -> String {
        let kept = format!("{id}.bad");
        let mut files = self.files.borrow_mut();
        if let Some(b) = files.remove(id) {
            files.insert(kept.clone(), b);
        }
        kept
    }

    fn failures(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.failures.borrow_mut())
    }

    fn now_unix(&self) -> Option<u64> {
        Some(*self.now.borrow())
    }
}

/// A file dropped onto the window, as egui-winit hands it to egui.
#[derive(Debug)]
pub struct Dropped(pub std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("the harness's dropped files have no contents".to_owned())
    }
}

/// The repository's machine library (the generic GRBL and LinuxCNC machines), read at compile
/// time.
pub fn library() -> BTreeMap<String, pathcraft_job::Machine> {
    let mut machines = BTreeMap::new();
    for text in LIBRARY {
        if let Ok(m) = pathcraft_job::Machine::from_json(text) {
            machines.insert(m.id.clone(), m);
        }
    }
    machines
}

/// The registry without a panic guard (tests only; the desktop app supplies its guarded one).
pub struct EngineDispatch {
    pub registry: Registry,
    pub ctx: Ctx,
}

impl EngineDispatch {
    /// Every registry command, files from `host`, an empty machine library.
    pub fn new(host: MemHost) -> Self {
        Self::over(Box::new(host), BTreeMap::new())
    }

    /// With the machine library of the repository's `machines/` ([`library`]).
    pub fn with_library(host: MemHost) -> Self {
        Self::over(Box::new(host), library())
    }

    /// Every registry command over any host and machine library.
    pub fn over(host: Box<dyn Host>, machines: BTreeMap<String, pathcraft_job::Machine>) -> Self {
        EngineDispatch {
            registry: Registry::new(),
            ctx: Ctx::new(host, machines),
        }
    }
}

impl Dispatch for EngineDispatch {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        self.registry.invoke(&mut self.ctx, id, params)
    }
}

/// The shell over `dispatch`, laid out at [`SIZE`] in the dark theme, after its first frames.
pub fn harness<'a>(shell: Shell) -> Harness<'a, Shell> {
    harness_sized(shell, SIZE)
}

/// The shell laid out at `size` points in the dark theme, after its first frames.
pub fn harness_sized<'a>(shell: Shell, size: [f32; 2]) -> Harness<'a, Shell> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(|ui: &mut egui::Ui, shell: &mut Shell| shell.ui(ui), shell);
    crate::apply_style(&h.ctx);
    h.run();
    h
}

/// A shell over the bare registry with in-memory files.
pub fn shell() -> Shell {
    Shell::new(Box::new(EngineDispatch::new(MemHost::default())))
}

/// A shell over the bare registry with in-memory files and the repository's machine library.
pub fn shell_with(host: MemHost) -> Shell {
    Shell::new(Box::new(EngineDispatch::with_library(host)))
}

/// The shell with a control inbox (`crate::control`), laid out like [`harness`]; each frame
/// serves the inbox first, as the desktop app does.
pub fn controlled<'a>(c: crate::control::Controlled) -> Harness<'a, crate::control::Controlled> {
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(
            |ui: &mut egui::Ui, c: &mut crate::control::Controlled| c.ui(ui),
            c,
        );
    crate::apply_style(&h.ctx);
    h.step();
    h
}

/// The buttons that may be on screen twice, one action under one name in two places (D62: an
/// action has one home; *Simulate* is the 3D view's alone, M2f.6): *Send to machine*, which
/// D148 puts in the ribbon and in the Program's inspector (M2k.1).
const SHOWN_TWICE: [&str; 1] = [crate::send::SEND];

/// One step of a [`Script`]: the label of the widget the user worked, and the commands the
/// step ran (a range of [`Shell::log`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub label: String,
    pub log: Range<usize>,
}

/// Drives the shell the way a user does: finds widgets by their label, clicks them, types into
/// them and chooses in them, and records which commands each step ran.
///
/// A widget that is not there fails the test: kittest's `get_by_label` panics (harness code
/// is test code).
pub struct Script<'h, 'a> {
    pub h: &'h mut Harness<'a, Shell>,
    pub steps: Vec<Step>,
    /// The labels of every button on screen after any step.
    pub buttons: std::collections::BTreeSet<String>,
    /// Run after every step with the step's label (the layout guard rails of M2b.8 check the
    /// 3D view's size with it); what it returns is kept in [`Script::failures`].
    pub check: Option<StepCheck>,
    /// The checks' failures, in order.
    pub failures: Vec<String>,
}

/// A check run after every step of a [`Script`]: an error describes what is wrong.
pub type StepCheck = fn(&Harness<'_, Shell>, &str) -> Result<(), String>;

impl<'h, 'a> Script<'h, 'a> {
    pub fn new(h: &'h mut Harness<'a, Shell>) -> Self {
        Script {
            h,
            steps: Vec::new(),
            buttons: Default::default(),
            check: None,
            failures: Vec::new(),
        }
    }

    /// With `check` run after every step.
    pub fn checked(h: &'h mut Harness<'a, Shell>, check: StepCheck) -> Self {
        Script {
            check: Some(check),
            ..Script::new(h)
        }
    }

    pub fn shell(&self) -> &Shell {
        self.h.state()
    }

    fn record(&mut self, label: &str, from: usize) {
        let to = self.h.state().log().len();
        self.steps.push(Step {
            label: label.to_owned(),
            log: from..to,
        });
        for node in self.h.query_all_by_role(egui::accesskit::Role::Button) {
            if let Some(l) = node.accesskit_node().label() {
                self.buttons.insert(l);
            }
        }
        if let Some(check) = self.check
            && let Err(e) = check(self.h, label)
        {
            self.failures.push(e);
        }
    }

    /// Unfolds a setup's properties first, a step of its own, when `label` is a row of them
    /// in the job tree and they are folded (M2c.6): a user unfolds the group first, so the
    /// scripts keep clicking "Stock of top".
    fn reveal(&mut self, label: &str) {
        if let Some(group) = crate::job_tree::properties_group(label)
            && self.h.state().tree_row(label).is_none()
            && self
                .h
                .state()
                .tree_row(&group)
                .is_some_and(|r| r.folded == Some(true))
        {
            let unfold = format!("{}{group}", crate::job_tree::UNFOLD);
            let from = self.h.state().log().len();
            self.press(&unfold);
            self.record(&unfold, from);
        }
    }

    /// The widget labelled `label`. A label of [`SHOWN_TWICE`] (one action under one name in
    /// two places, M2b.19) may be on screen twice: the ribbon's, drawn first, is the one.
    fn node<'s>(&'s self, label: &'s str) -> egui_kittest::Node<'s> {
        if SHOWN_TWICE.contains(&label)
            && let Some(n) = self.h.get_all_by_label(label).next()
        {
            return n;
        }
        self.h.get_by_label(label)
    }

    fn press(&mut self, label: &str) {
        self.node(label).scroll_to_me();
        self.h.run();
        self.node(label).click();
        self.settle();
    }

    /// Lets frames run until the shell is idle, then until it settles. A long command on the
    /// engine's thread (the desktop app's worker) answers after a while however fast the
    /// machine is, and the shell repaints every frame until it does; `run` alone allows only a
    /// few frames, so a click that starts one would pass or fail with the machine's load.
    fn settle(&mut self) {
        self.h.step();
        for _ in 0..ENGINE_WAIT_FRAMES {
            if !self.h.state().busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.h.step();
        }
        assert!(
            !self.h.state().busy(),
            "the engine did not answer within {ENGINE_WAIT_FRAMES} frames"
        );
        self.h.run();
    }

    /// Leaves the field being typed in, as a click beside it does, and lets a frame run: what
    /// leaving it shows (a problem under it, or one gone, M2b.20) moves the rows under it
    /// before the next step clicks one of them. The fields carry no line of hint that a
    /// problem would take the place of (M2d.3).
    pub fn leave(&mut self) {
        if let Some(id) = self.h.ctx.memory(|m| m.focused()) {
            self.h.ctx.memory_mut(|m| m.surrender_focus(id));
        }
        self.h.run();
    }

    /// Clicks the widget labelled `label`.
    pub fn click(&mut self, label: &str) {
        self.reveal(label);
        let from = self.h.state().log().len();
        self.press(label);
        self.record(label, from);
    }

    /// Clicks the file dialog button `button` (Open…, Save as…, Import part…, Export G-code…,
    /// the start screen's and the program node's) with a file dialog that picks `path`, as a
    /// user choosing that file in it: the ribbon has no field to type a path into (M2c.9). The
    /// shell's own dialog (a test's [`FakeDialog`], or none) is put back after the click, so
    /// what that dialog was asked does not include this pick.
    pub fn pick_file(&mut self, button: &str, path: &str) {
        let fake = FakeDialog::default();
        fake.pick(path);
        let own = self.h.state_mut().files.dialog.replace(Box::new(fake));
        self.click(button);
        self.h.state_mut().files.dialog = own;
        self.h.run();
    }

    /// Clicks the button labelled `label`, for a label another widget shares.
    pub fn click_button(&mut self, label: &str) {
        self.reveal(label);
        let from = self.h.state().log().len();
        let role = egui::accesskit::Role::Button;
        self.h.get_by_role_and_label(role, label).scroll_to_me();
        self.h.run();
        self.h.get_by_role_and_label(role, label).click();
        self.h.run();
        self.record(label, from);
    }

    /// Opens the menu of the widget labelled `label` with a secondary click (a job tree
    /// operation row's, M2b.21).
    pub fn open_menu(&mut self, label: &str) {
        let from = self.h.state().log().len();
        self.h.get_by_label(label).scroll_to_me();
        self.h.run();
        self.h.get_by_label(label).click_secondary();
        self.h.run();
        self.record(label, from);
    }

    /// Clicks the first of the widgets labelled `label`, for a button every row of a list has
    /// (the Verify tab's *Locate*).
    pub fn click_first(&mut self, label: &str) {
        let from = self.h.state().log().len();
        if let Some(n) = self.h.get_all_by_label(label).next() {
            n.scroll_to_me();
        }
        self.h.run();
        if let Some(n) = self.h.get_all_by_label(label).next() {
            n.click();
        }
        self.h.run();
        self.record(label, from);
    }

    /// Clicks the widget labelled `label` and runs `frames` frames, for what keeps repainting
    /// (playback while it plays), where running until the UI settles would never end.
    pub fn click_frames(&mut self, label: &str, frames: usize) {
        let from = self.h.state().log().len();
        self.node(label).click();
        self.h.run_steps(frames);
        self.record(label, from);
    }

    /// Presses `key` with `modifiers` held (a keyboard shortcut, M2b.14), a step labelled
    /// `label`: the action the key runs.
    pub fn key(&mut self, label: &str, modifiers: Modifiers, key: Key) {
        let from = self.h.state().log().len();
        self.h.key_press_modifiers(modifiers, key);
        self.h.run();
        self.record(label, from);
    }

    /// Lets `frames` frames pass without input, as a user waiting (a step labelled `wait`).
    pub fn wait(&mut self, frames: usize) {
        let from = self.h.state().log().len();
        self.h.run_steps(frames);
        self.record("wait", from);
    }

    /// Replaces the text of the field labelled `label`, as a user selecting it all and typing.
    pub fn type_into(&mut self, label: &str, text: &str) {
        self.reveal(label);
        let from = self.h.state().log().len();
        self.press(label);
        self.h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        self.h.run();
        self.h.key_press(Key::Backspace);
        self.h.get_by_label(label).type_text(text);
        self.h.run();
        self.record(label, from);
    }

    /// Moves the pointer to `pos` (points) and lets the frames run, a step labelled `label`:
    /// hovering, for the 3D view's hover highlight.
    pub fn hover_at(&mut self, label: &str, pos: egui::Pos2) {
        let from = self.h.state().log().len();
        self.h.hover_at(pos);
        self.h.run();
        self.record(label, from);
    }

    /// Clicks the primary button at `pos` (points) with `modifiers` held, a step labelled
    /// `label`: a click on the 3D view's canvas, which has no accessibility label of its own.
    pub fn click_at(&mut self, label: &str, pos: egui::Pos2, modifiers: Modifiers) {
        let from = self.h.state().log().len();
        self.h.hover_at(pos);
        self.h.run();
        self.h.event(egui::Event::ModifiersChanged(modifiers));
        self.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        });
        self.h.run();
        self.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        });
        self.h.run();
        self.h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        self.h.run();
        self.record(label, from);
    }

    /// Drags the widget labelled `from` with the primary button to `to` (points), in a few
    /// moves, and drops it there: a step labelled `label` (a [`crate::actions::GESTURES`]
    /// name), the job tree's drag of an operation's row (M2c.7).
    pub fn drag(&mut self, label: &str, from: &str, to: egui::Pos2) {
        let start = self.log_len();
        self.hold(from, to);
        self.h.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        self.h.run();
        self.h.remove_cursor();
        self.h.run();
        self.record(label, start);
    }

    /// Drags on the 3D view's canvas with the primary button along `path` (points: pressed at
    /// the first, moved through the others, let go at the last), `modifiers` held, a step
    /// labelled `label`: a drag of a handle of *Move / turn* (M2e.7). A path of one point is a
    /// click.
    pub fn drag_canvas(&mut self, label: &str, path: &[egui::Pos2], modifiers: Modifiers) {
        let start = self.log_len();
        let (Some(&first), Some(&last)) = (path.first(), path.last()) else {
            return;
        };
        self.h.hover_at(first);
        self.h.run();
        self.h.event(egui::Event::ModifiersChanged(modifiers));
        self.h.event(egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        });
        self.h.run();
        for p in path.iter().skip(1) {
            self.h.hover_at(*p);
            self.h.run();
        }
        self.h.event(egui::Event::PointerButton {
            pos: last,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        });
        self.h.run();
        self.h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        self.h.run();
        self.record(label, start);
    }

    /// Presses the primary button on the widget labelled `from` and moves the pointer to `to`
    /// in a few moves, keeping the button down: a drag in progress (for a snapshot). It is no
    /// step; [`Script::drag`] drops it.
    pub fn hold(&mut self, from: &str, to: egui::Pos2) {
        self.node(from).scroll_to_me();
        self.h.run();
        let at = self.node(from).rect().center();
        self.h.hover_at(at);
        self.h.run();
        self.h.drag_at(at);
        self.h.run();
        for k in 1..=4u8 {
            self.h.hover_at(at.lerp(to, f32::from(k) / 4.0));
            self.h.run();
        }
    }

    /// Where to drop a dragged row of the job tree for it to go just before the row labelled
    /// `row` (`after`: just after it): a quarter of a row above or below the row's middle.
    pub fn tree_drop_point(&self, row: &str, after: bool) -> egui::Pos2 {
        let r = self.h.get_by_label(row).rect();
        let dy = crate::job_tree::ROW_HEIGHT / 4.0;
        r.center() + egui::vec2(0.0, if after { dy } else { -dy })
    }

    fn log_len(&self) -> usize {
        self.h.state().log().len()
    }

    /// Drops files onto the window (a step labelled `label`, a [`crate::actions::DROPS`] name).
    pub fn drop_files(&mut self, label: &str, paths: &[&str]) {
        let from = self.h.state().log().len();
        for p in paths {
            self.h
                .input_mut()
                .dropped_files
                .push(std::sync::Arc::new(Dropped(std::path::PathBuf::from(p))));
        }
        self.h.run();
        self.record(label, from);
    }

    /// Opens the combo box labelled `label` and picks `option`, for a label another widget
    /// shares (the setup editor's *Stock* and the 3D view's *Stock* checkbox).
    pub fn choose_combo(&mut self, label: &str, option: &str) {
        let from = self.h.state().log().len();
        let role = egui::accesskit::Role::ComboBox;
        self.h.get_by_role_and_label(role, label).scroll_to_me();
        self.h.run();
        self.h.get_by_role_and_label(role, label).click();
        self.h.run();
        self.h.get_by_label(option).click();
        self.h.run();
        self.record(label, from);
    }

    /// Opens the combo box labelled `label` and picks `option`.
    pub fn choose(&mut self, label: &str, option: &str) {
        let from = self.h.state().log().len();
        self.press(label);
        self.h.get_by_label(option).click();
        self.h.run();
        self.record(label, from);
    }
}

/// Where a click into the job tree's empty space lands (M2c.11): below its last row, near the
/// bottom of the panel, farther from any row than egui's interact radius.
pub fn tree_space_pos(h: &Harness<'_, Shell>) -> egui::Pos2 {
    let r = h.get_by_label(crate::job_tree::SPACE).rect();
    egui::pos2(r.center().x, r.bottom() - 24.0)
}

/// The accessibility description of the one node labelled `label`, empty without one: what a
/// tooltip says where a note moved into it (M2d.3: a field's hint, a heading's or a group
/// title's explanation, a ribbon button's note), or a changed field's note (M2d.5).
pub fn description<S>(h: &Harness<'_, S>, label: &str) -> String {
    h.get_by_label(label)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

/// Where a click on the 3D view's canvas picks nothing: its bottom left corner, inside it by
/// 4 points. `None` without a canvas.
pub fn empty_view_pos(shell: &Shell) -> Option<egui::Pos2> {
    Some(shell.view().canvas()?.left_bottom() + egui::vec2(4.0, -4.0))
}

/// Clicks into the job tree's empty space (a step labelled [`crate::job_tree::SPACE`]): nothing
/// is selected, and the inspector shows the job's overview (M2c.11).
pub fn click_tree_space(s: &mut Script<'_, '_>) {
    let pos = tree_space_pos(s.h);
    s.click_at(crate::job_tree::SPACE, pos, Modifiers::NONE);
}

/// [`Script::pick_file`] outside a script: clicks the file dialog button `button` with a file
/// dialog that picks `path`.
pub fn pick_file(h: &mut Harness<'_, Shell>, button: &str, path: &str) {
    Script::new(h).pick_file(button, path);
}

/// Opens the folded details of every message card on screen (M2b.11), as a user clicks
/// *Details*: for tests that read a message as reported (its code, command and place).
pub fn open_message_details(h: &mut Harness<'_, Shell>) {
    let n = h.get_all_by_label(crate::messages::DETAILS).count();
    for i in 0..n {
        // Scrolled into the Messages tab's view first: a header outside it takes no click.
        if let Some(node) = h.get_all_by_label(crate::messages::DETAILS).nth(i) {
            node.scroll_to_me();
        }
        h.run();
        if let Some(node) = h.get_all_by_label(crate::messages::DETAILS).nth(i) {
            node.click();
        }
        h.run();
    }
}

/// The owner's `.stp` case as the shell once sent it (fixed in #106): an import whose
/// `job.edit` names the part's format `stp`, which the job format cannot read, so the edit is
/// refused with `invalid_job` and, under it, `parse` at the patch in the params. Needs an open
/// job; for the Messages tab's tests and snapshot (M2b.11).
pub fn stp_params_error(shell: &mut Shell) {
    let part = serde_json::json!({
        "id": "bracket",
        "source": { "path": crate::abs!("/w/bracket.stp"), "sha256": "0".repeat(64), "format": "stp" },
    });
    shell.begin(crate::messages::Scope::Import);
    shell.edit(
        "job.edit",
        serde_json::json!({ "patch": [{ "op": "add", "path": "/parts/-", "value": part }] }),
    );
}

/// Where the middle of the first chord of curve `curve` of drawing `part` is on the 3D view's
/// canvas, as drawn last frame (to click or hover a contour, M2b.6).
pub fn contour_pos(shell: &Shell, part: &str, curve: usize) -> Option<egui::Pos2> {
    let v = shell.view();
    let d = v.pick_scene()?.drawing(part)?;
    let first = d.chords_of(curve)?.start;
    let [a, b] = *d.lines.get(first)?;
    v.screen_pos([0, 1, 2].map(|k| (f64::from(a[k]) + f64::from(b[k])) / 2.0))
}

/// Where face `face` of solid `part` is on the 3D view's canvas, as drawn last frame, while an
/// operation's faces are chosen (M2h.11): the middle of one of its triangles, where a pick
/// finds that face. `None` when the face is not in front anywhere (turned away, or behind
/// another part) or no faces are being chosen.
pub fn solid_face_pos(shell: &mut Shell, part: &str, face: usize) -> Option<egui::Pos2> {
    let middles: Vec<[f64; 3]> = shell
        .view()
        .pick_scene()?
        .face_triangles(part, face)
        .map(|[a, b, c]| [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0))
        .collect();
    let want = crate::view3d::pick::Picked::Face {
        part: part.to_owned(),
        face,
    };
    middles.into_iter().find_map(|m| {
        let pos = shell.view().screen_pos(m)?;
        (shell.view_mut().pick_at(pos).as_ref() == Some(&want)).then_some(pos)
    })
}

/// Where edge `edge` of solid `part` is on the 3D view's canvas, as drawn last frame, while a
/// chamfer's edges are chosen (M2j.17): the middle of one of its chords, where a pick finds
/// that edge. `None` when the edge is nowhere in front or no edges are being chosen.
pub fn solid_edge_pos(shell: &mut Shell, part: &str, edge: usize) -> Option<egui::Pos2> {
    let middles: Vec<[f64; 3]> = shell
        .view()
        .pick_scene()?
        .edge_lines(part, edge)
        .into_iter()
        .map(|[a, b]| [0, 1, 2].map(|k| (a[k] + b[k]) / 2.0))
        .collect();
    let want = crate::view3d::pick::Picked::Edge {
        part: part.to_owned(),
        edge,
    };
    middles.into_iter().find_map(|m| {
        let pos = shell.view().screen_pos(m)?;
        (shell.view_mut().pick_at(pos).as_ref() == Some(&want)).then_some(pos)
    })
}

/// Where the offered facet of solid `part` whose outward normal is `normal` (the scene's frame,
/// snapped) is on the 3D view's canvas, as drawn last frame, while that part is laid flat
/// (M2e.6, M2g.7): its centroid, when a pick there finds that facet. `None` when no offered
/// facet has that normal or it is hidden.
pub fn face_pos(shell: &mut Shell, part: &str, normal: [f64; 3]) -> Option<egui::Pos2> {
    let view = shell.view_mut();
    if view.laying() != Some(part) {
        return None;
    }
    for i in 0..view.offered_facets() {
        let Some((n, centroid)) = view.offered_facet(i) else {
            continue;
        };
        if n != normal {
            continue;
        }
        let pos = view.screen_pos(centroid)?;
        if let crate::view3d::face::FacePick::Face(f) = view.face_at(pos)
            && f.facet == i
        {
            return Some(pos);
        }
    }
    None
}

/// Chooses the contours `curves` (indices from 0) of drawing `part` for the operation whose
/// editor is open, as a user does in the selection mode (M2d.1): *Select geometry*, a click in
/// the 3D view on each contour that is to change, *Done*. The choice is then in the editor's
/// form; its Apply sends it. An error names what went wrong.
pub fn choose_contours(s: &mut Script<'_, '_>, part: &str, curves: &[usize]) -> Result<(), String> {
    s.click(crate::geometry_mode::SELECT_GEOMETRY);
    let Some(m) = s.shell().geometry_mode().cloned() else {
        return Err("Select geometry: the mode did not start".to_owned());
    };
    if m.part != part {
        return Err(format!("Select geometry: the mode chooses from {}", m.part));
    }
    for c in 0..m.count {
        if m.chosen.contains(&c) == curves.contains(&c) {
            continue;
        }
        let Some(pos) = contour_pos(s.shell(), part, c) else {
            return Err(format!("contour {} of {part} is not on the canvas", c + 1));
        };
        s.click_at("click a contour in the 3D view", pos, Modifiers::NONE);
    }
    let mut want = curves.to_vec();
    want.sort_unstable();
    want.dedup();
    let chosen = s.shell().geometry_mode().map(|m| m.chosen.clone());
    if chosen.as_ref() != Some(&want) {
        return Err(format!("the mode chose {chosen:?}, not {want:?}"));
    }
    s.click(crate::geometry_mode::DONE);
    if s.shell().geometry_mode().is_some() {
        return Err("Done: the mode did not end".to_owned());
    }
    Ok(())
}

/// The first toolpath segment of class `class` that a pick at the middle of it, as drawn last
/// frame, finds (not a drawing chord or another segment beside it): its index and where it is.
pub fn pickable_segment(
    h: &mut Harness<'_, Shell>,
    class: pathcraft_engine::preview::MoveClass,
) -> Option<(usize, egui::Pos2)> {
    let t = h.state().view().pick_scene()?.toolpath.clone()?;
    for (i, &c) in t.classes.iter().enumerate() {
        if pathcraft_engine::preview::MoveClass::from_byte(c) != Some(class) {
            continue;
        }
        let (Some(a), Some(b)) = (t.points.get(i), t.points.get(i + 1)) else {
            continue;
        };
        let mid = [0, 1, 2].map(|k| (f64::from(a.tip[k]) + f64::from(b.tip[k])) / 2.0);
        let Some(pos) = h.state().view().screen_pos(mid) else {
            continue;
        };
        if let Some(crate::view3d::pick::Picked::Segment(s)) = h.state_mut().view_mut().pick_at(pos)
            && s.index == i
        {
            return Some((i, pos));
        }
    }
    None
}

/// Fills in the new setup's editor (after *Add setup*): id `id`, a box stock of `size` (mm)
/// where the editor places it by default (centred on the part, the part's top on the stock's
/// top, M2c.3; from the job frame's zero without a part), aluminium, and the coordinate origin
/// on the stock's top front left corner, clicked in the origin corner picker (M2b.15). None of
/// these but the placement has a default, so each is given. A job's first setup is quiet
/// (M2c.10): its editor asks no name and names it `top`, so `id` is typed only where the editor
/// asks for it (a second setup); its *Add* is [`crate::editors::ADD_PROPERTIES`].
pub fn fill_new_setup(s: &mut Script<'_, '_>, id: &str, size: [u32; 3]) {
    if s.h.query_by_label("Setup name").is_some() {
        s.type_into("Setup name", id);
    }
    for (axis, size) in ["x", "y", "z"].into_iter().zip(size) {
        s.type_into(&format!("Stock size (mm) {axis}"), &size.to_string());
    }
    s.choose("Material", "Aluminium");
    s.click("Origin: top front left corner");
}

/// The state of review C28 (M2b.8): a new job, the part at `part_path` imported (a large STEP
/// part, in the review), and a setup `top` whose stock is the part's box grown by 2 mm, with no
/// operations yet, so that export is locked with a long reason beside the part's long box.
pub fn build_part_setup(s: &mut Script<'_, '_>, part_path: &str) -> Result<(), String> {
    let message = |s: &Script<'_, '_>| format!("{:?}", s.shell().problem_lines());
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", part_path);
    let part = s
        .shell()
        .job()
        .and_then(|j| j["parts"][0]["id"].as_str())
        .unwrap_or_default()
        .to_owned();
    if part.is_empty() {
        return Err(format!("Import part: no part: {}", message(s)));
    }
    s.click("Job");
    s.click("Add setup");
    // The part's box grown by 2 mm on every side, first as a box (M2h.7's Fit to part)...
    s.type_into("Fit margin (mm)", "2");
    s.click("Fit to part");
    s.choose("Material", "Aluminium");
    s.click("Origin: top front left corner");
    s.click(crate::editors::ADD_PROPERTIES);
    if s.shell().selected_setup() != Some("top") {
        return Err(format!(
            "Add the properties: top is not selected: {}",
            message(s)
        ));
    }
    // ...then as the review had it, the format's `from_part`, which follows the part when it
    // moves: the editor no longer offers it (M2h.7), but a file that has it keeps it.
    s.h.state_mut().edit(
        "job.edit",
        serde_json::json!({ "patch": [{ "op": "replace", "path": "/setups/0/stock/shape",
            "value": { "from_part": { "part": part, "offset": 2.0 } } }] }),
    );
    s.h.run();
    Ok(())
}

/// Builds the M1 pocket job (`corpus/07-pocket-rect/job.json`) from nothing through the ribbon,
/// the job tree and the tool, part, setup and operation editors, with the drawing at
/// `part_path`: a new job named `07-pocket-rect` for the first machine of the library, the
/// 6 mm flat end mill, the drawing moved by (10, 10, 15), the 80 × 60 × 15 mm aluminium stock,
/// and the pocket 4 mm deep in steps of 2 mm with a helical entry. An error names the step
/// that went wrong.
pub fn build_pocket_job(s: &mut Script<'_, '_>, part_path: &str) -> Result<(), String> {
    build_pocket_job_to(s, part_path, PocketStage::Operation)
}

/// How far [`build_pocket_job_to`] builds the pocket job: each stage includes the ones before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PocketStage {
    /// The new job and its tool.
    Job,
    /// The drawing imported and moved.
    Part,
    /// The setup added and selected.
    Setup,
    /// The pocket added and selected: the whole job, not calculated.
    Operation,
}

/// [`build_pocket_job`] up to `stage` (the 3D view's empty states, M2b.10).
pub fn build_pocket_job_to(
    s: &mut Script<'_, '_>,
    part_path: &str,
    stage: PocketStage,
) -> Result<(), String> {
    let message = |s: &Script<'_, '_>| format!("{:?}", s.shell().problem_lines());
    // Job tab: a new job for the first machine of the library, named in the job's inspector
    // (nothing selected).
    s.click("New job");
    if s.shell().job().is_none() {
        return Err(format!("New job: no job is open: {}", message(s)));
    }
    s.type_into("Job name", "07-pocket-rect");
    s.click(crate::editors::APPLY_JOB);
    if s.shell().job().and_then(|j| j["meta"]["name"].as_str()) != Some("07-pocket-rect") {
        return Err(format!("Apply job: the job is not named: {}", message(s)));
    }

    // The tool: Add tool (Job tab) opens its editor in the inspector, and the tool is a node
    // of the job tree once added (M2b.17).
    s.click("Add tool");
    for (label, text) in [
        ("Tool name", "flat6"),
        ("Tool description", "6 mm flat"),
        ("Cutter diameter (mm)", "6"),
        ("Flute length (mm)", "20"),
        ("Shank diameter (mm)", "6"),
        ("Stickout (mm)", "30"),
        ("Gauge length (mm)", "70"),
        ("Flutes", "2"),
    ] {
        s.type_into(label, text);
    }
    s.click("Centre cutting");
    s.click("Add the tool");
    if !s.shell().problem_lines().is_empty() {
        return Err(format!("Add the tool: {}", message(s)));
    }
    if s.shell().selection() != &Selection::Tool("flat6".into()) {
        return Err(format!(
            "Add the tool: flat6 is not selected: {}",
            message(s)
        ));
    }
    if stage == PocketStage::Job {
        return Ok(());
    }

    // Geometry tab: import the drawing; its id comes from the file name.
    s.click("Geometry");
    s.pick_file("Import part…", part_path);
    let part = s
        .shell()
        .job()
        .and_then(|j| j["parts"][0]["id"].as_str())
        .unwrap_or_default()
        .to_owned();
    if part.is_empty() || s.shell().selection() != &Selection::Part(part) {
        return Err(format!("Import part: no part selected: {}", message(s)));
    }
    for (label, text) in [
        ("Position (mm) x", "10"),
        ("Position (mm) y", "10"),
        ("Position (mm) z", "15"),
    ] {
        s.type_into(label, text);
    }
    s.click("Apply part");
    if stage == PocketStage::Part {
        return Ok(());
    }

    // Job tab: a setup, edited in the inspector; it becomes the active setup. Its stock is
    // 80 × 60 × 15 mm, centred on the drawing (10 to 70 by 10 to 50, at Z 15) with the
    // drawing on its top, the default placement: the corpus job's box from 0, 0, 0 to 80, 60,
    // 15. The job's first setup is quiet (M2c.10): its properties, named `top`.
    s.click("Job");
    s.click("Add setup");
    fill_new_setup(s, "top", [80, 60, 15]);
    s.click(crate::editors::ADD_PROPERTIES);
    if s.shell().selected_setup() != Some("top") {
        return Err(format!(
            "Add the properties: top is not selected: {}",
            message(s)
        ));
    }
    if stage == PocketStage::Setup {
        return Ok(());
    }

    // Toolpaths tab: the pocket.
    s.click("Toolpaths");
    s.click("Add pocket");
    for (label, text) in [
        ("Operation name", "pocket"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "1000"),
        ("Plunge feed (mm/min)", "300"),
        ("Bottom (mm)", "-4"),
        ("Step down (mm)", "2"),
    ] {
        s.type_into(label, text);
    }
    s.choose("Entry", "Helix");
    s.type_into("Helix radius (mm)", "2");
    s.type_into("Helix angle (deg)", "3");
    // The corpus job's helix errs where it has no room (it predates D164's fallback): the
    // switch a new pocket's helix starts with on goes off.
    if s.h
        .query_by_label("Plunge where the helix does not fit")
        .is_some_and(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    {
        s.click("Plunge where the helix does not fit");
    }
    s.click("Add the operation");
    if s.shell().selection() != &Selection::Op("pocket".into()) {
        return Err(format!(
            "Add the operation: pocket is not selected: {}",
            message(s)
        ));
    }
    Ok(())
}
