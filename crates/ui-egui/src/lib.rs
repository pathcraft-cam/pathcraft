//! egui desktop UI front end: the shell of architecture §9.1 (D42).
//!
//! The shell draws the layout (ribbon with its always-visible strip, left panel, 3D view,
//! inspector, bottom panel, status bar) and runs every action as a registry command through a
//! [`Dispatch`] the front end supplies: the desktop app wraps `Registry::invoke` in its
//! last-resort panic guard (§13), a test uses the bare registry ([`harness`]). The shell holds no
//! CAM logic; each command it runs is logged as that command, copyable for the CLI or MCP.
//! A long command (Calculate, Export, opening a playback) runs where it does not hold the
//! window, through [`Dispatch::start`] and [`Dispatch::poll`]; the shell stays live meanwhile
//! and lets no other command run ([`busy`], M2e.8).
//!
//! Fonts: egui's bundled fonts, with fonts the front end supplies in front of them ([`fonts`];
//! AGENTS.md rule 8, D45).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// The engine's CommandError carries every diagnostic; errors are the cold path.
#![allow(clippy::result_large_err)]

pub mod actions;
pub mod align;
pub mod anchor;
pub mod arrange;
pub mod autosave;
pub mod basics;
mod bottom_panel;
pub mod busy;
pub mod context_menu;
pub mod control;
mod corner_picker;
pub mod crossings;
mod editors;
pub mod empty_state;
pub mod export;
mod failed_view;
pub mod files;
pub mod findings;
mod fixtures;
pub mod fonts;
mod form;
pub mod geometry_mode;
#[cfg(any(test, feature = "harness"))]
pub mod harness;
pub mod icons;
pub(crate) mod inlay;
pub mod job_tree;
mod labels;
pub mod lay_flat;
pub mod libraries;
mod library_link;
pub mod machine_library;
pub mod messages;
pub mod move_turn;
pub mod nest;
pub mod op_copy;
pub mod panels;
pub mod path_prompt;
pub mod pcb;
pub mod placement;
pub mod prefs;
pub mod program_bar;
pub mod replace_file;
mod ribbon;
pub mod rotary;
pub mod selection;
pub mod send;
mod shortcuts;
mod simulation;
pub mod status_bar;
mod stock_size;
pub mod theme;
pub mod tool_drawing;
pub mod tool_library;
pub mod units;
pub mod view3d;
mod workspace;

pub use messages::Message;
pub use workspace::OpStatus;
pub use workspace::Selection;
// Where simulation playback is, for the G-code tab (`Shell::current_line`, M2.6).
pub use view3d::playback::PlaybackLine;

pub use egui;

use egui::Ui;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;

/// Runs registry commands for the shell. Every UI action goes through here, so the UI has no
/// path to the engine that the CLI and MCP lack (§9).
///
/// A front end with a worker thread runs a long command ([`busy::LONG`]) there:
/// [`Dispatch::start`] hands it over and [`Dispatch::poll`] returns its result in a later frame.
/// The defaults run it at once, as [`Dispatch::invoke`]. Whichever ran it, the result is the
/// same (architecture §10); the shell applies it with the same code ([`busy`]).
pub trait Dispatch {
    /// `Registry::invoke`: `{ "value", "diagnostics" }` or the command's error.
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError>;

    /// Starts `id`: [`Started::Done`] with its result when it finished at once (the default
    /// runs it here), [`Started::Running`] when it runs on and [`Dispatch::poll`] returns its
    /// result. The shell starts nothing and invokes nothing while one runs.
    fn start(&mut self, id: &str, params: Value) -> Started {
        Started::Done(self.invoke(id, params))
    }

    /// The result of the command [`Dispatch::start`] left running, once it is in; `None` while
    /// it runs. A dispatcher that can no longer deliver it (its thread has gone) returns an
    /// error, never `None` for ever.
    fn poll(&mut self) -> Option<Result<Value, CommandError>> {
        None
    }

    /// Starts `id` beside the frames (M2l.11: playback's `sim.advance`, which a step at a
    /// tilted index makes take seconds): [`Started::Done`] when it finished within `wait`
    /// seconds (the default runs it here), [`Started::Running`] when it runs on and
    /// [`Dispatch::poll_background`] returns its result. Unlike [`Dispatch::start`] the shell is
    /// not busy meanwhile: a command invoked or started after it waits for it on the engine's
    /// thread, which keeps its result for [`Dispatch::poll_background`].
    fn start_background(&mut self, id: &str, params: Value, _wait: f64) -> Started {
        Started::Done(self.invoke(id, params))
    }

    /// The result of the command [`Dispatch::start_background`] left running, once it is in
    /// (with `block`, once it is done); `None` while it runs, or when none does. A dispatcher
    /// that can no longer deliver it returns an error, never `None` for ever.
    fn poll_background(&mut self, _block: bool) -> Option<Result<Value, CommandError>> {
        None
    }

    /// Whether [`Dispatch::cancel`] can stop a command this dispatcher left running (M2e.9).
    /// The default runs every command at once, so there is never one to stop.
    fn can_cancel(&self) -> bool {
        false
    }

    /// Asks the command [`Dispatch::start`] left running to stop: it then ends with the error
    /// `cancelled`, having changed nothing, or, when it was done already, with its result.
    /// False when nothing runs that could be asked (the default).
    fn cancel(&mut self) -> bool {
        false
    }

    /// What the command [`Dispatch::start`] left running reported last (M2l.3): the stage of
    /// its pipeline and which plans came from the cache. `None` while it reported nothing, or
    /// when the dispatcher cannot tell (the default).
    fn progress(&self) -> Option<pathcraft_engine::progress::Snapshot> {
        None
    }
}

/// What [`Dispatch::start`] did.
#[derive(Debug)]
pub enum Started {
    /// It ran to its end: the result.
    Done(Result<Value, CommandError>),
    /// It runs on; [`Dispatch::poll`] returns its result.
    Running,
}

/// A monotonic clock in seconds, supplied by the front end, that bounds the work of a frame
/// (playback's stock, M2e.2: `view3d::playback::STOCK_BUDGET`). It decides only how much is
/// done in a frame, never what a command returns or writes (architecture §10).
pub trait WorkClock {
    fn seconds(&self) -> f64;
}

/// Commands run once or more a frame while playback plays (M2e.2): the Commands tab shows a run
/// of them, one after another in consecutive frames, as one entry with its count and the last
/// call, which gives the same result alone (`sim.advance` depends only on its params and the
/// session's program).
pub const COLLAPSED: &[&str] = &["sim.advance"];

/// The ribbon tabs (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RibbonTab {
    Job,
    Geometry,
    Toolpaths,
}

impl RibbonTab {
    pub const ALL: [RibbonTab; 3] = [RibbonTab::Job, RibbonTab::Geometry, RibbonTab::Toolpaths];

    pub fn label(self) -> &'static str {
        match self {
            RibbonTab::Job => "Job",
            RibbonTab::Geometry => "Geometry",
            RibbonTab::Toolpaths => "Toolpaths",
        }
    }
}

/// The bottom panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Verify,
    Gcode,
    Commands,
    Messages,
}

impl BottomTab {
    pub const ALL: [BottomTab; 4] = [
        BottomTab::Verify,
        BottomTab::Gcode,
        BottomTab::Commands,
        BottomTab::Messages,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BottomTab::Verify => "Verify",
            BottomTab::Gcode => "G-code",
            BottomTab::Commands => "Commands",
            BottomTab::Messages => "Messages",
        }
    }
}

/// One command the shell ran, as the Commands tab shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandRecord {
    pub id: String,
    /// The call's params; for a run of [`COLLAPSED`] calls, the last one's.
    pub params: Value,
    /// `None` on success, else the error code and message.
    pub error: Option<(String, String)>,
    /// The calls this entry stands for: 1, or a run of [`COLLAPSED`] calls one after another,
    /// all but the last successful.
    pub count: usize,
}

impl CommandRecord {
    /// The same command for the CLI: `pathcraft-cli call <id> '<params>'` (POSIX quoting).
    pub fn cli_line(&self) -> String {
        let params = serde_json::to_string(&self.params).unwrap_or_else(|_| "{}".to_owned());
        format!(
            "pathcraft-cli call {} '{}'",
            self.id,
            params.replace('\'', r"'\''")
        )
    }
}

/// The desktop UI's state and layout.
pub struct Shell {
    dispatch: Box<dyn Dispatch>,
    ribbon: RibbonTab,

    bottom: BottomTab,
    /// The setups of the open job and the selected one (filled from M2.3 on).
    setups: Vec<String>,
    setup: Option<String>,
    log: Vec<CommandRecord>,
    /// The front end's clock for a frame's work budget; without one, playback's stock gets to
    /// the clock's step in one call each frame.
    work_clock: Option<Box<dyn WorkClock>>,
    /// The params of playback's `sim.advance` running beside the frames (M2l.11), for the
    /// Commands tab once its result is in.
    advance_params: Option<Value>,
    /// Frames shown so far, and the frame of the last call logged as a run of [`COLLAPSED`]
    /// calls: a call of the same id in that frame or the next joins its entry.
    frame: u64,
    collapsed_at: Option<u64>,
    /// Problems found while starting (machine library, fonts); shown in the Messages tab, never
    /// dropped.
    notices: Vec<String>,
    /// Registry commands available, from `command.list` on the first frame.
    command_count: Option<usize>,
    started: bool,
    /// The open job, the editors and the calculations (M2.3).
    ws: workspace::Workspace,
    /// The 3D view (M2.4); its data comes from `view.scene`.
    view: view3d::View3d,
    /// The view shows an older state of the job: reload it before it is next drawn.
    view_stale: bool,
    /// The setup the view was last loaded for.
    view_setup: Option<String>,
    /// The operation whose frame it was last loaded in (a rotary setup's, M6.16,
    /// [`Shell::scene_op`]).
    view_op: Option<String>,
    /// The playback line the G-code tab last followed (file, line).
    followed: Option<(usize, usize)>,
    /// Something the panels drawn earlier in the frame show changed: draw another frame.
    repaint: bool,
    /// The bottom panel's G-code and Commands tabs and the export's path and last result (M2.5).
    panel: bottom_panel::Panel,
    /// File dialogs, the settings store, the recent files and the examples (M2b.5).
    files: files::Files,
    /// The Messages tab (M2b.3).
    msgs: messages::Messages,
    /// The user's tool library (M2b.25).
    library: tool_library::ToolLibrary,
    /// The machine editors: the library's window and the job's inline machine (M2n.1).
    machines: machine_library::MachineLibrary,
    /// The user's tool libraries (M2i.6, `libraries.rs`); `library` shows the first.
    libraries: Vec<libraries::LibraryView>,
    /// The tools an operation's Tool choice offers (`library_link.rs`), worked out when the
    /// libraries or the job change, not every frame.
    offered: std::sync::Arc<Vec<serde_json::Value>>,
    /// A library store under way whose values the action itself puts into the job
    /// (`library_link.rs`): the refresh that follows a library's change is left out.
    linking: bool,
    /// The name of the library `library` shows: it stays the same one while it is there,
    /// whatever libraries are added beside it.
    library_shown: Option<String>,
    /// Where the 3D view was drawn last frame, for the toast over it.
    central: egui::Rect,
    /// Where each region of the layout was drawn last frame (the layout guard rails, M2b.8).
    regions: Regions,
    /// The unsaved edits prompt, the undo note and the window title (M2b.14).
    basics: basics::Basics,
    /// The panels' collapsed states and sizes (M2b.9).
    panes: panels::Panes,
    /// The export toast and the "Program out of date" prompt (M2b.23, D61).
    export_ui: export::ExportUi,
    /// The prompt for an operation's outer contours in place of its regions ([`crossings`]).
    crossings: crossings::Crossings,
    /// The preferences and their dialog (M2c.4).
    prefs: prefs::PrefsState,
    /// *Send to machine*'s host and last outcome (M2k.1).
    send: send::SendState,
    autosave: autosave::Autosave,
    /// An operation's contours being chosen in the 3D view (M2d.1).
    geometry_mode: Option<geometry_mode::GeometryMode>,
    /// A part being laid flat by a click on one of its faces (M2e.6).
    lay_flat: Option<lay_flat::LayFlatMode>,
    /// The anchor points of parts' poses read so far (D87, M2g.15).
    anchors: anchor::Anchors,
    /// A part being moved and turned with the 3D view's handles (M2e.7).
    move_turn: Option<move_turn::MoveTurnMode>,
    /// The long command under way, and what applies its result (M2e.8, [`busy`]).
    long: Option<busy::Long>,
    /// The UI's clock at the start of this frame, s (egui's input time).
    now: f64,
    /// Files dropped while a long command ran: opened once it is done.
    dropped: Vec<Result<String, String>>,
    /// The control channel serves this shell: a long command keeps the open job for `ui.state`
    /// ([`busy::Long::open_job`]).
    controlled: bool,
}

/// Where the regions of the layout were drawn in a frame, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regions {
    pub ribbon: egui::Rect,
    pub status_bar: egui::Rect,
    pub bottom: egui::Rect,
    pub left: egui::Rect,
    pub inspector: egui::Rect,
    /// The 3D view's panel (its canvas is [`view3d::View3d::canvas`]).
    pub view: egui::Rect,
    /// The program bar at the foot of the 3D view's column (M2g.10); nothing while it is
    /// hidden (no job or no setup).
    pub program_bar: egui::Rect,
}

impl Default for Regions {
    fn default() -> Self {
        let r = egui::Rect::NOTHING;
        Regions {
            ribbon: r,
            status_bar: r,
            bottom: r,
            left: r,
            inspector: r,
            view: r,
            program_bar: r,
        }
    }
}

impl Shell {
    pub fn new(dispatch: Box<dyn Dispatch>) -> Self {
        Shell {
            dispatch,
            ribbon: RibbonTab::Job,

            bottom: BottomTab::Verify,
            setups: Vec::new(),
            setup: None,
            log: Vec::new(),
            work_clock: None,
            advance_params: None,
            frame: 0,
            collapsed_at: None,
            notices: Vec::new(),
            command_count: None,
            started: false,
            ws: workspace::Workspace::default(),
            view: view3d::View3d::new(),
            view_stale: true,
            view_setup: None,
            view_op: None,
            followed: None,
            repaint: false,
            panel: bottom_panel::Panel::default(),
            files: files::Files::default(),
            msgs: messages::Messages::default(),
            library: tool_library::ToolLibrary::default(),
            machines: machine_library::MachineLibrary::default(),
            libraries: Vec::new(),
            linking: false,
            offered: std::sync::Arc::default(),
            library_shown: None,
            central: egui::Rect::NOTHING,
            regions: Regions::default(),
            basics: basics::Basics::default(),
            panes: panels::Panes::default(),
            export_ui: export::ExportUi::default(),
            crossings: crossings::Crossings::default(),
            prefs: prefs::PrefsState::default(),
            send: send::SendState::default(),
            autosave: autosave::Autosave::default(),
            geometry_mode: None,
            lay_flat: None,
            anchors: anchor::Anchors::default(),
            move_turn: None,
            long: None,
            now: 0.0,
            dropped: Vec::new(),
            controlled: false,
        }
    }

    /// The front end's clock for bounding a frame's work (playback's stock, M2e.2).
    pub fn with_work_clock(mut self, clock: Box<dyn WorkClock>) -> Self {
        self.work_clock = Some(clock);
        self
    }

    /// The front end installed the 3D view's GPU renderer (`view3d::gpu::install`).
    pub fn with_gpu_view(mut self) -> Self {
        self.view.set_gpu(true);
        self
    }

    pub fn view(&self) -> &view3d::View3d {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut view3d::View3d {
        &mut self.view
    }

    /// Reloads the 3D view from the open job (`view.scene` with `session: true`, for the
    /// selected setup; a job without a setup shows its parts in the job frame, M2b.10). Call
    /// it after anything that changes what the view shows: opening a job, an edit, a
    /// Calculate. `view.scene` imports the job's parts again, which takes seconds for a large
    /// STEP part, so it runs as a long command ([`busy`], M2e.9); [`Shell::scene_loaded`]
    /// applies it.
    pub fn refresh_view(&mut self) {
        if self.busy() {
            // Once the long command under way is done (the central panel reloads it then).
            self.view_stale = true;
            return;
        }
        // The area an operation whose contours are chosen would cut follows the job (M2d.2).
        self.job_changed_while_choosing();
        let mut params = json!({ "session": true });
        if let Some(s) = &self.setup {
            params["setup"] = json!(s);
        }
        // The selected operation of a rotary setup: the part turned to its index (M6.16).
        let op = self.scene_op();
        if let Some(o) = &op {
            params["op"] = json!(o);
        }
        let setup = self.setup.clone();
        self.drive(busy::Next::Run(busy::Run {
            id: "view.scene".to_owned(),
            params,
            doing: "Loading the 3D view".to_owned(),
            then: busy::Task::Scene { setup, op },
        }));
    }

    /// Applies the `view.scene` [`Shell::refresh_view`] started for `setup`.
    pub(crate) fn scene_loaded(
        &mut self,
        setup: Option<String>,
        op: Option<String>,
        result: Result<Value, CommandError>,
    ) {
        // The first calculation of the setup shown: fit the view to it, once (M2b.21).
        if let Some(s) = &setup
            && self.ws.fit_pending.remove(s)
        {
            self.view.fit_next_load();
        }
        // With the last calculation's program, failing or out of date (M2b.13).
        self.load_scene(result);
        // The coordinate origin is named after the setup's work offset register.
        let register = self
            .ws
            .job
            .as_ref()
            .zip(setup.as_deref())
            .and_then(|(j, id)| {
                let i = j.setup_index(id)?;
                j.setups().get(i)?["wcs"]["register"]
                    .as_str()
                    .map(str::to_owned)
            });
        self.view.set_origin_label(register);
        self.view_stale = false;
        self.view_setup = setup;
        self.view_op = op;
        // The placement notices of the new scene (M2b.16, D59).
        self.update_notices();
        // The status bar, drawn before the view, shows the scene's bounding boxes.
        self.repaint = true;
    }

    /// A cancelled `view.scene`: the view shows that it was not loaded (it loads again when the
    /// job or the selected setup changes).
    pub(crate) fn scene_cancelled(
        &mut self,
        setup: Option<String>,
        op: Option<String>,
        error: CommandError,
    ) {
        self.view.load(Err(error));
        self.view_stale = false;
        self.view_setup = setup;
        self.view_op = op;
        self.update_notices();
        self.cancel_note(
            "Loading the 3D view cancelled: it shows nothing until the job or the selected \
             setup changes"
                .to_owned(),
        );
    }

    /// Adds problems found while starting; they stay visible in the Messages tab.
    pub fn with_notices(mut self, notices: Vec<String>) -> Self {
        for n in notices {
            self.notice(n);
        }
        self
    }

    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// Every command run so far, oldest first.
    pub fn log(&self) -> &[CommandRecord] {
        &self.log
    }

    pub fn ribbon_tab(&self) -> RibbonTab {
        self.ribbon
    }

    pub fn bottom_tab(&self) -> BottomTab {
        self.bottom
    }

    /// Where each region of the layout was drawn last frame.
    pub fn regions(&self) -> Regions {
        self.regions
    }

    pub fn command_count(&self) -> Option<usize> {
        self.command_count
    }

    /// Runs registry command `id` and records it in the Commands tab. While a long command
    /// runs ([`Shell::busy`]) it runs nothing and returns `command_running`, recorded as well:
    /// the dispatcher would make the window wait for the long command (no UI path gets here
    /// then; this is the safety net).
    pub fn call(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        let result = match self.refusal(id) {
            Some(e) => Err(e),
            None => self.dispatch.invoke(id, params.clone()),
        };
        self.record(id, params, &result);
        result
    }

    /// Records a command's call in the Commands tab.
    fn record(&mut self, id: &str, params: Value, result: &Result<Value, CommandError>) {
        let error = result
            .as_ref()
            .err()
            .map(|e| (e.code.clone(), e.message.clone()));
        let collapse = COLLAPSED.contains(&id);
        let recent = self
            .collapsed_at
            .is_some_and(|f| self.frame <= f.saturating_add(1));
        match self.log.last_mut() {
            // A run of calls made once or more a frame is one entry (`COLLAPSED`).
            Some(last) if collapse && recent && last.id == id && last.error.is_none() => {
                last.params = params;
                last.error = error;
                last.count = last.count.saturating_add(1);
            }
            _ => self.log.push(CommandRecord {
                id: id.to_owned(),
                params,
                error,
                count: 1,
            }),
        }
        self.collapsed_at = collapse.then_some(self.frame);
    }

    /// First frame: ask the registry what it offers, through the same path as every action.
    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        match self.call("command.list", json!({})) {
            Ok(v) => {
                self.command_count = v["value"].as_array().map(Vec::len);
                if self.command_count.is_none() {
                    self.notice("command.list returned no command list".to_owned());
                }
            }
            Err(e) => self.notice(format!("command.list failed: {}: {}", e.code, e.message)),
        }
        // The machine library, for new jobs and the machine node.
        match self.call("machine.list", json!({})) {
            Ok(v) => self.ws.machines = v["value"].as_array().cloned().unwrap_or_default(),
            Err(e) => self.notice(format!("machine.list failed: {}: {}", e.code, e.message)),
        }
        // The first machine of the library is the one for a new job until another is chosen.
        if let Some(first) = self.ws.machines.first().and_then(|m| m["id"].as_str()) {
            self.ws.new_machine = first.to_owned();
        }
        // The preferences (M2c.4): the default machine, once the library is known.
        self.load_prefs();
        self.load_recent();
        // The panels as the user left them (M2b.9).
        self.load_layout();
        // The user's tool libraries (M2i.6), or the demo tools of a fresh installation.
        self.reload_libraries();
        // A default tool library of a new job that is not one here (M2i.9).
        self.check_default_libraries();
        // The jobs a PathCraft that did not close left written aside (M2i.10).
        self.load_autosave();
        // The last job, when the preferences ask for it (M2i.12), once the recovery offers
        // are answered ([`Shell::open_last_job`]).
        self.prefs.open_last_pending = self.prefs().open_last;
    }

    /// Draws the whole window into `ui` (the root `Ui` of the frame).
    pub fn ui(&mut self, ui: &mut Ui) {
        self.frame = self.frame.wrapping_add(1);
        self.now = ui.input(|i| i.time);
        self.start();
        // A long command's result, applied before anything shows the state it changes; while
        // one runs, what the widgets say about it (M2e.8).
        self.poll_long();
        self.publish_busy(ui.ctx());
        // The tooltip delay and the hints the preferences ask for (M2c.4).
        self.apply_prefs(ui.ctx());
        // The last job at start (M2i.12), after any recovery offer and before the files named
        // on the command line, which go first.
        self.open_last_job();
        // Files dropped onto the window (M2b.5), before anything shows the job.
        self.drop_files(ui.ctx());
        // The window's close button and the keyboard (M2b.14), before anything is drawn.
        self.close_request(ui.ctx());
        self.shortcuts(ui.ctx());
        // The open job written aside while it has unsaved edits (M2i.10).
        self.autosave_frame(ui.ctx());
        // Playback's clock and the stock at its step, before anything shows the step (M2e.2).
        // While a long command runs the clock waits: the stock could not follow it.
        if !self.busy() {
            self.play_frame(ui.ctx());
        }
        use theme::color;
        use theme::panel_frame;
        // The layout's guard rails (M2b.8): the ribbon and the status bar have fixed heights,
        // and the bottom and side panels never take the room the 3D view keeps
        // (`theme::size::view_min`), however they are dragged.
        let layout = PanelSizes::of(ui.available_rect_before_wrap().size());
        let ribbon = egui::Panel::top("ribbon")
            .frame(panel_frame(color::RIBBON))
            .exact_size(theme::size::RIBBON_PANEL)
            .show(ui, |ui| self.ribbon_ui(ui))
            .response
            .rect;
        let status_bar = egui::Panel::bottom("status_bar")
            .frame(panel_frame(color::APP))
            .exact_size(theme::size::STATUS_BAR)
            .show(ui, |ui| self.status_ui(ui))
            .response
            .rect;
        // The bottom and side panels collapse (M2b.9): the bottom panel to its row of tabs,
        // the side panels to a strip; the 3D view takes the room. An open panel starts at the
        // size the user gave it, within the same limits.
        use panels::Pane;
        self.panes.bottom_line = !self.is_collapsed(Pane::Bottom) && self.bottom_one_line();
        let bottom = if self.is_collapsed(Pane::Bottom) {
            egui::Panel::bottom("bottom_panel_collapsed")
                .frame(panel_frame(color::PANEL))
                .resizable(false)
                .exact_size(panels::BOTTOM_COLLAPSED)
                .show(ui, |ui| self.bottom_tabs(ui))
                .response
                .rect
        } else if self.panes.bottom_line {
            // No verification yet: the panel is its tab row and a line high, and the inspector
            // and the 3D view keep the rest (M2l.2).
            egui::Panel::bottom("bottom_panel_line")
                .frame(panel_frame(color::PANEL))
                .resizable(false)
                .exact_size(BOTTOM_MIN)
                .show(ui, |ui| self.bottom_ui(ui))
                .response
                .rect
        } else {
            egui::Panel::bottom("bottom_panel")
                .frame(panel_frame(color::PANEL))
                .resizable(true)
                .default_size(self.pane_default(Pane::Bottom, layout.bottom.0))
                .size_range(BOTTOM_MIN..=layout.bottom.1)
                .show(ui, |ui| self.bottom_ui(ui))
                .response
                .rect
        };
        let left = if self.is_collapsed(Pane::Tree) {
            egui::Panel::left("left_panel_collapsed")
                .frame(panels::strip_frame())
                .resizable(false)
                .exact_size(panels::STRIP)
                .show(ui, |ui| self.collapsed_ui(ui, Pane::Tree))
                .response
                .rect
        } else {
            egui::Panel::left("left_panel")
                .frame(panel_frame(color::PANEL))
                .resizable(true)
                .default_size(self.pane_default(Pane::Tree, layout.left.0))
                .size_range(SIDE_MIN..=layout.left.1)
                .show(ui, |ui| {
                    self.side_header(ui, Pane::Tree);
                    // While a long command runs: greyed, under the overlay with Cancel (M2e.9).
                    // The overlay says why, so the greyed tree has no tooltip of its own.
                    let area = ui.available_rect_before_wrap();
                    let idle = !self.busy();
                    ui.add_enabled_ui(idle, |ui| self.left_ui(ui));
                    self.busy_overlay(ui, area);
                })
                .response
                .rect
        };
        // The fixtures of the setup the 3D view shows (M2l.6), as the job holds them; that
        // setup's editor draws them as its fields give them when the inspector shows it.
        self.show_job_fixtures();
        // The stock a setup's editor gives while it is edited (M2l.5): set again by that editor
        // when the inspector shows it.
        self.view.set_draft_stock(None);
        let inspector = if self.is_collapsed(Pane::Inspector) {
            egui::Panel::right("inspector_collapsed")
                .frame(panels::strip_frame())
                .resizable(false)
                .exact_size(panels::STRIP)
                .show(ui, |ui| self.collapsed_ui(ui, Pane::Inspector))
                .response
                .rect
        } else {
            egui::Panel::right("inspector")
                .frame(panel_frame(color::PANEL))
                .resizable(true)
                .default_size(self.pane_default(Pane::Inspector, layout.inspector.0))
                .size_range(SIDE_MIN..=layout.inspector.1)
                .show(ui, |ui| {
                    self.side_header(ui, Pane::Inspector);
                    // Enter on a row of the job tree (M2b.24): the inspector's first field or
                    // button takes the keyboard focus.
                    if std::mem::take(&mut self.ws.focus_inspector) {
                        theme::focus_next_here(ui);
                    }
                    self.busy_region(ui, |shell, ui| shell.inspector_ui(ui));
                })
                .response
                .rect
        };
        // The program bar (M2g.10): the selected setup's program, at the foot of the 3D view's
        // column, between the canvas and the bottom panel, while the job has a setup.
        let program_bar = if self.program_bar().is_some() {
            egui::Panel::bottom("program_bar")
                .frame(
                    panel_frame(color::GROUP)
                        .stroke(egui::Stroke::new(1.0, color::GROUP_STROKE))
                        .inner_margin(egui::Margin::symmetric(theme::space::M as i8, 4)),
                )
                .resizable(false)
                .exact_size(program_bar::HEIGHT)
                .show(ui, |ui| self.program_bar_ui(ui))
                .response
                .rect
        } else {
            egui::Rect::NOTHING
        };
        let central = egui::CentralPanel::default()
            .frame(panel_frame(color::APP))
            .show(ui, |ui| {
                // Reload what the view shows after the job, a calculation or the selected
                // setup changed, before drawing it; after a long command that runs (M2e.8).
                if !self.busy()
                    && (self.view_stale
                        || self.view_setup != self.setup
                        || self.view_op != self.scene_op())
                {
                    if self.ws.job.is_some() {
                        // A job without a setup too: its parts, in the job frame (M2b.10).
                        self.refresh_view();
                    } else {
                        // No job: nothing to ask the engine for.
                        let e = CommandError::new(
                            pathcraft_engine::code::NO_OPEN_JOB,
                            "no job is open",
                        );
                        self.view.load(Err(e));
                        self.view_stale = false;
                        self.view_setup = None;
                        self.view_op = None;
                        self.update_notices();
                    }
                }
                self.central = ui.max_rect();
                // An operation's contours being chosen (M2d.1): the view draws and picks them.
                self.sync_geometry_mode();
                // A part being laid flat (M2e.6): the view picks its faces.
                self.sync_lay_flat();
                // A part being moved and turned (M2e.7): the view draws its handles.
                self.sync_move_turn();
                // One selection state (M2g.6): the job tree's selection is the view's.
                self.sync_view_selection();
                // The selected part's anchor (D87, M2g.15): the view marks it.
                self.sync_anchor_mark();
                self.view.ui(ui);
                // The colour key is the switch of the move classes drawn (M2i.2).
                if let Some(c) = self.view.take_key_click() {
                    self.toggle_class(c);
                }
                // The selected node's menu on a right click in the view (M2f.5), which first
                // selected what it was on; none while an operation's contours are chosen.
                if self.geometry_mode.is_none()
                    && self.ws.job.is_some()
                    && let Some(canvas) = self.view.canvas_response().cloned()
                {
                    if canvas.secondary_clicked() {
                        self.view_clicks();
                    }
                    canvas.context_menu(|ui| {
                        let node = self.ws.selection.clone();
                        self.node_menu(ui, &node);
                    });
                }
                // The canvas's buttons wait while a long command runs (M2e.8).
                ui.add_enabled_ui(!self.busy(), |ui| {
                    if self.geometry_mode.is_some() {
                        // The mode's banner in place of what to do next.
                        self.geometry_banner_ui(ui);
                    } else if self.lay_flat.is_some() {
                        // Laying a part flat (M2e.6): its banner, with Cancel.
                        self.lay_flat_banner_ui(ui);
                    } else if self.move_turn.is_some() {
                        // Moving and turning a part (M2e.7): its banner, Done and Cancel.
                        self.move_turn_banner_ui(ui);
                    } else {
                        // What to do next while the canvas has no toolpath to show (M2b.10).
                        self.empty_state_ui(ui);
                    }
                    // No job: the start screen in the view's place (M2b.5).
                    if self.ws.job.is_none() {
                        self.start_screen(ui);
                    }
                });
            });
        self.regions = Regions {
            ribbon,
            status_bar,
            bottom,
            left,
            inspector,
            view: central.response.rect,
            program_bar,
        };
        // A control of the bar moved the step: its stock at once (after a long command).
        if !self.busy() {
            self.follow_stock(ui.ctx());
        }
        self.view_clicks();
        self.lay_flat_clicks();
        self.move_turn_drags();
        self.follow_playback();
        // The sizes the user dragged the panels to, and the bottom panel opened by a blocking
        // finding or a new error (M2b.9), before the toast that error would show.
        self.panels_after_frame(ui.ctx());

        self.drop_hint(ui.ctx());
        let central = self.central;
        self.toast_ui(ui.ctx(), central);
        self.export_toast_ui(ui.ctx(), central);
        self.note_ui(ui.ctx(), central);
        self.prompt_ui(ui.ctx());
        self.recalculate_prompt_ui(ui.ctx());
        self.reselect_prompt_ui(ui.ctx());
        // The tool library window (M2d.8), then the prompts that open over it.
        self.library_window_ui(ui.ctx());
        self.machine_window_ui(ui.ctx());
        self.delete_prompt_ui(ui.ctx());
        self.library_leave_ui(ui.ctx());
        self.import_prompt_ui(ui.ctx());
        self.feeds_prompt_ui(ui.ctx());
        self.copy_prompt_ui(ui.ctx());
        self.chip_load_ui(ui.ctx());
        self.prefs_ui(ui.ctx());
        self.recovery_ui(ui.ctx());
        // Over whatever dialog's action it stands in for (M2l.14).
        self.path_prompt_ui(ui.ctx());
        self.title_ui(ui.ctx());
        // The keyboard focus, visible on whatever widget has it (M2b.24).
        theme::focus_ring(ui.ctx());
        if std::mem::take(&mut self.repaint) {
            ui.ctx().request_repaint();
        }
    }
}

/// The least height of the bottom panel (its tab row and a line) and width of a side panel.
pub(crate) const BOTTOM_MIN: f32 = 80.0;
const SIDE_MIN: f32 = 160.0;

/// The default and the greatest size of the bottom panel (height) and of the side panels
/// (width) in a window: whatever the panels are dragged to, the 3D view keeps
/// [`theme::size::view_min`] (M2b.8). The side panels share the width the view leaves in the
/// proportion of their defaults (290 and 330 points); the bottom panel starts at 200 points,
/// or a quarter of a lower window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSizes {
    pub bottom: (f32, f32),
    pub left: (f32, f32),
    pub inspector: (f32, f32),
}

impl PanelSizes {
    pub fn of(window: egui::Vec2) -> Self {
        let view = theme::size::view_min(window);
        // The program bar (M2g.10) is taken from the 3D view's column too.
        let height = window.y
            - theme::size::RIBBON_PANEL
            - theme::size::STATUS_BAR
            - program_bar::HEIGHT
            - view.y;
        let bottom_max = height.max(BOTTOM_MIN);
        let bottom = (200.0f32.min(window.y / 4.0)).clamp(BOTTOM_MIN, bottom_max);
        let sides = (window.x - view.x).max(2.0 * SIDE_MIN);
        let side = |default: f32| {
            let max = (sides * default / 620.0).max(SIDE_MIN);
            (default.min(max), max)
        };
        PanelSizes {
            bottom: (bottom, bottom_max),
            left: side(290.0),
            inspector: side(330.0),
        }
    }
}

/// The look (§9.1): dark theme only, PathCraft's palette, spacing and text sizes
/// ([`theme`]).
pub fn apply_style(ctx: &egui::Context) {
    theme::apply(ctx);
}

#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod action_tests;
#[cfg(test)]
mod align_tests;
#[cfg(test)]
mod anchor_tests;
#[cfg(test)]
mod area_tests;
#[cfg(test)]
mod arrange_tests;
#[cfg(test)]
mod basics_tests;
#[cfg(test)]
mod bottom_tests;
#[cfg(test)]
mod busy_tests;
#[cfg(test)]
mod cancel_tests;
#[cfg(test)]
mod chamfer_picking_tests;
#[cfg(test)]
mod context_menu_tests;
#[cfg(test)]
mod crossings_tests;
#[cfg(test)]
mod edge_selection_tests;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod empty_state_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod face_selection_tests;
#[cfg(test)]
mod failed_view_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod geometry_mode_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod inlay_tests;
#[cfg(test)]
mod move_turn_tests;
#[cfg(test)]
mod pcb_tests;
#[cfg(test)]
mod pocket_picking_tests;
#[cfg(test)]
mod profile_picking_tests;
#[cfg(test)]
mod program_bar_tests;
#[cfg(test)]
mod unused_parts_tests;

#[cfg(test)]
mod cut_region_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod ribbon_tests;
#[cfg(test)]
mod rotary_tests;
#[cfg(test)]
mod selection_body_tests;
#[cfg(test)]
mod selection_filter_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod send_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod words_tests;
