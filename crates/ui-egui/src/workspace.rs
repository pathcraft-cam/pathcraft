//! The open job as the shell sees it, and the actions on it (architecture §9.1).
//!
//! The shell keeps no job model of its own: after every command that may change the job it
//! asks the engine for it again (`job.get`), and everything it shows is read from that answer.
//! Every action is a registry command run through [`Shell::call`], so it is logged as that
//! command.
//!
//! **Out of date** (D42, calculation is manual): a successful or failed calculation of a setup
//! (`job.run` on the session's job) keeps the job as it was calculated. An operation is up to
//! date while everything its result depends on is unchanged since then: the machine, the
//! parts, its setup (stock, WCS, clearance, …), its tool, itself, and every operation before it
//! in run order (they leave the stock it starts from). Comparing the stored job with the
//! current one, rather than collecting the `changed` pointers of each edit, makes an undo back
//! to the calculated state up to date again.

use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use pathcraft_engine::CommandError;
use pathcraft_engine::Location;
use pathcraft_engine::commands::run::VERIFICATION_FAILED;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

use crate::form::Form;

/// The job open in the session, as `job.get` last returned it.
#[derive(Debug, Clone)]
pub(crate) struct JobState {
    pub job: Value,
    pub path: Option<String>,
    pub modified: bool,
    /// Summaries of the steps `job.undo` and `job.redo` would take, next first.
    pub undo: Vec<String>,
    pub redo: Vec<String>,
}

impl JobState {
    pub fn setups(&self) -> &[Value] {
        self.job["setups"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn setup_index(&self, id: &str) -> Option<usize> {
        self.setups().iter().position(|s| s["id"] == id)
    }

    pub fn ops(&self, setup: usize) -> &[Value] {
        self.setups()
            .get(setup)
            .and_then(|s| s["operations"].as_array())
            .map_or(&[], Vec::as_slice)
    }

    /// Setup index and run-order index of an operation.
    pub fn find_op(&self, id: &str) -> Option<(usize, usize)> {
        self.setups().iter().enumerate().find_map(|(s, setup)| {
            setup["operations"]
                .as_array()?
                .iter()
                .position(|o| o["id"] == id)
                .map(|o| (s, o))
        })
    }

    pub fn ids(&self, list: &str) -> Vec<String> {
        self.job[list]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn position(&self, list: &str, id: &str) -> Option<usize> {
        self.job[list]
            .as_array()?
            .iter()
            .position(|x| x["id"] == id)
    }

    /// The machine id (a reference into the library, or an inline machine's own id).
    pub fn machine_id(&self) -> Option<&str> {
        let m = &self.job["machine"];
        m["ref"]["id"]
            .as_str()
            .or_else(|| m["inline"]["id"].as_str())
    }
}

/// The last calculation of a setup.
#[derive(Debug, Clone)]
pub(crate) struct Calc {
    /// The job as it was calculated.
    pub snapshot: Value,
    /// `job.run`'s value, or its error code and message.
    pub outcome: Result<Value, (String, String)>,
    /// What the Verify tab shows of it (M2.5): the oracle's findings and the pipeline's
    /// diagnostics, with the acknowledged warnings.
    pub report: crate::findings::VerifyReport,
    /// A program the oracle failed, as `sim.stock` read it for the 3D view (M2b.13), or why
    /// it could not be read; `None` when the oracle did not fail one.
    pub failed: Option<Result<std::sync::Arc<crate::view3d::failed::FailedProgram>, String>>,
}

impl Calc {
    /// Its verdict in words and colour (M2b.12, D57).
    pub fn verdict(&self) -> crate::findings::Verdict {
        let outcome = match &self.outcome {
            Ok(_) => Ok(()),
            Err((code, _)) => Err(code.as_str()),
        };
        crate::findings::Verdict::of(outcome, &self.report)
    }
}

/// A calculation under way ([`Shell::calculate`]): the setups still to calculate, and the one
/// whose commands run.
pub(crate) struct Calculation {
    queue: std::collections::VecDeque<String>,
    total: usize,
    /// The export to go on with once it is done (*Recalculate*, D61).
    then: Option<crate::export::Ask>,
    at: Option<Calculating>,
}

/// One setup's calculation: what its commands returned so far.
struct Calculating {
    id: String,
    /// The job as it is calculated.
    snapshot: Value,
    doing: String,
    stage: Stage,
    outcome: Result<Value, (String, String)>,
    report: Option<Value>,
    ops: Option<Value>,
    diagnostics: Vec<Value>,
    error: Option<Value>,
    failed: Option<Result<std::sync::Arc<crate::view3d::failed::FailedProgram>, String>>,
}

/// The command of a setup's calculation whose result comes next.
enum Stage {
    /// `job.run`.
    Run,
    /// `sim.render_png`, after `verification_failed`.
    Render,
    /// `sim.stock` of the failing program.
    Stock,
}

/// The next command of `at`'s calculation.
fn calc_step(mut c: Calculation, at: Calculating, id: &str, params: Value) -> Next {
    let doing = at.doing.clone();
    c.at = Some(at);
    Next::Run(Run {
        id: id.to_owned(),
        params,
        doing,
        then: Task::Calc(Box::new(c)),
    })
}

/// What the engine said of a setup's plans (M2g.3, `toolpath.plans`): for the job it was asked
/// for, the operations the next calculation plans again; `None` when it could not say (an
/// error), and every operation of a changed setup is then out of date, as the job tells.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plans {
    pub job: Value,
    pub to_plan: Option<std::collections::BTreeSet<String>>,
}

/// An operation's state in the list (§9.1: verified or out of date).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpStatus {
    /// Calculated and verified, and nothing it depends on changed since.
    Verified,
    /// Its last calculation failed (the error code), and nothing changed since: blocking
    /// findings in its own lines or the error points at it, or the failure points at no
    /// operation at all (then every operation of the setup carries it, M2b.18).
    Failed(String),
    /// Its setup's last calculation failed (the error code) with blocking findings in other
    /// operations' lines and none listed in its own, and nothing changed since (M2b.18): it is
    /// not the failure, but nothing of the program is verified either.
    NotVerified(String),
    /// Never calculated, or its plan changed since (M2g.3: the engine does not hold the plan
    /// the next calculation needs for it).
    OutOfDate,
    /// Switched off (the eye on its row in the job tree, M2d.4); it is not calculated.
    Disabled,
}

impl OpStatus {
    pub fn label(&self) -> String {
        match self {
            OpStatus::Verified => "verified".to_owned(),
            OpStatus::Failed(code) => format!("failed: {code}"),
            OpStatus::NotVerified(_) => "not verified".to_owned(),
            OpStatus::OutOfDate => "out of date".to_owned(),
            OpStatus::Disabled => "switched off".to_owned(),
        }
    }
}

/// What the inspector edits: a node of the job tree (M2b.17, [`crate::job_tree`]), or an item
/// not added yet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    /// The job's machine.
    Machine,
    /// The job's tool list.
    Tools,
    /// A tool of the job, by id.
    Tool(String),
    /// A new tool of the job, not yet added.
    NewTool,
    /// A laser head of the job's `lasers`, by id (M2m.3).
    Laser(String),
    /// A new laser of the job, not yet added (M2m.3).
    NewLaser,
    /// A group of the job's tools in the job tree (M2i.8): those from the library of this
    /// name, or (`None`) those not in a library.
    ToolGroup(Option<String>),
    /// The job's parts.
    Parts,
    Part(String),
    /// A setup, by id; selecting it makes it the active setup.
    Setup(String),
    /// One aspect of a setup (its stock, origin, workholding or clearance): the setup's
    /// editor, scrolled to it.
    SetupItem(String, SetupItem),
    /// One of a setup's two groups in the job tree (M2c.6): its properties (the setup's
    /// editor) or its operations (what they are, and where one is added).
    Group(String, SetupGroup),
    /// A new setup, not yet added.
    NewSetup,
    Op(String),
    /// A new operation of this kind (`facing`, `profile`, `pocket`, `drill`), not yet added.
    NewOp(String),
    /// The nesting editor of a setup, by id (M5.20, `crate::nest`): copies of the parts packed
    /// onto its stock.
    Nest(String),
    /// The inlay form of a flat-bottom V-carving, by id (M5.40, `crate::inlay`): its plug,
    /// with the plug's setup and mirrored part, not yet added.
    NewInlay(String),
    /// The calculated program of a setup (its G-code and its export state).
    Program(String),
    /// A placeholder row of the job tree for what the job still needs (M2b.18): the inspector
    /// shows where that is done, and selecting it shows the ribbon tab for it. It is no node
    /// of the job and runs nothing.
    Todo(crate::job_tree::Todo),
}

/// What a setup holds besides its operations, each a node under it in the job tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupItem {
    Stock,
    Origin,
    Workholding,
    Clearance,
}

/// The groups of a setup's rows in the job tree (M2c.6): its properties (the [`SetupItem`]s)
/// and its operations, each a row of its own that folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupGroup {
    Properties,
    Operations,
}

impl SetupGroup {
    /// Its name in the tree and in its row's label ("Properties of top").
    pub fn label(self) -> &'static str {
        match self {
            SetupGroup::Properties => "Properties",
            SetupGroup::Operations => "Operations",
        }
    }
}

impl SetupItem {
    pub const ALL: [SetupItem; 4] = [
        SetupItem::Stock,
        SetupItem::Origin,
        SetupItem::Workholding,
        SetupItem::Clearance,
    ];

    /// Its name in the tree and in its row's label ("Stock of top").
    pub fn label(self) -> &'static str {
        match self {
            SetupItem::Stock => "Stock",
            SetupItem::Origin => "Origin",
            SetupItem::Workholding => "Workholding",
            SetupItem::Clearance => "Clearance",
        }
    }

    /// The setup editor's field that shows it, by its pointer in the setup.
    pub fn pointer(self) -> &'static str {
        match self {
            SetupItem::Stock => "/stock/shape",
            SetupItem::Origin => "/wcs/origin",
            SetupItem::Workholding => "/workholding",
            SetupItem::Clearance => "/clearance",
        }
    }
}

impl Selection {
    /// The setup the selection belongs to, which becomes the active one: a setup, an item of
    /// it, its program, or one of its operations (looked up in `job`).
    pub(crate) fn setup<'a>(&'a self, job: Option<&'a JobState>) -> Option<&'a str> {
        match self {
            Selection::Setup(s)
            | Selection::SetupItem(s, _)
            | Selection::Group(s, _)
            | Selection::Program(s)
            | Selection::Nest(s) => Some(s),
            Selection::Todo(t) => t.setup(),
            Selection::Op(id) | Selection::NewInlay(id) => {
                let j = job?;
                let (s, _) = j.find_op(id)?;
                j.setups().get(s)?["id"].as_str()
            }
            _ => None,
        }
    }
}

/// A field an editor focuses when it is next drawn (click-to-locate from the Messages tab):
/// the editor's key, the field's pointer in the value it edits, and the message, shown beside
/// the field. A node of the job tree under a setup only reveals its field (`reveal`): the
/// editor scrolls to it without marking or focusing it (M2b.17).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Focus {
    pub editor: String,
    pub pointer: String,
    pub note: String,
    pub reveal: bool,
}

/// The shell's editing state.
#[derive(Default)]
pub(crate) struct Workspace {
    pub job: Option<JobState>,
    /// `machine.list`.
    pub machines: Vec<Value>,
    pub calcs: BTreeMap<String, Calc>,
    /// Setups calculated for the first time whose scene the 3D view has not shown yet: it is
    /// fitted to it once, so the new toolpath is in view (M2b.21).
    pub fit_pending: std::collections::BTreeSet<String>,
    pub last_result: Option<String>,
    pub selection: Selection,
    pub forms: BTreeMap<String, Form>,
    /// The editor (its form's key) whose *Close* asks what to do with its changes not applied
    /// yet (M2g.5): *Apply*, *Discard* or keep editing.
    pub close_prompt: Option<String>,
    /// The editor whose prompt's *Apply* was clicked, and the pass it was clicked in: it
    /// closes once the apply went through (M2g.5, `crate::editors`).
    pub close_after: Option<(String, u64)>,
    pub focus: Option<Focus>,
    /// The places in the command log of the checks run on leaving an editor's field (M2b.20),
    /// so that tests tell them from an apply's own check.
    pub on_leave: Vec<usize>,
    /// True while an answer of the unsaved-edits prompt replaces the open job (`discard` of
    /// `job.new` and `job.open`).
    pub discard: bool,
    /// The machine of a new job: the first of the library (M2c.9: the Machine node changes
    /// the job's).
    pub new_machine: String,
    /// The job tree's nodes the user folded or unfolded from how they start (M2b.17: the tool
    /// library starts folded, the rest unfolded), by their row labels.
    pub fold_toggled: std::collections::BTreeSet<String>,
    /// The PCB board preset's fields (M5.9, `crate::pcb`) and the copper thickness of the
    /// last board it filled in, which seeds a new isolation's depth.
    pub pcb: crate::pcb::Preset,
    pub pcb_copper: Option<f64>,
    /// The operations and the parts hidden in the 3D view with the eye on their rows (M2g.2),
    /// by id: view state, not the job's. No undo step and no status change; a new job or a job
    /// opened starts with everything shown.
    pub hidden_ops: std::collections::BTreeSet<String>,
    pub hidden_parts: std::collections::BTreeSet<String>,
    /// Operations *Replace file…* switched off because the part's new file has none of their
    /// picked faces (D169, `crate::replace_file`), each with the part's id: their editors say
    /// so while they stay switched off and select all of the part.
    pub lost_selection: std::collections::BTreeMap<String, String>,
    /// The part whose *Replace file…* waits for its path (the dialog, or the path prompt
    /// where the dialog failed, M2l.14).
    pub replacing: Option<String>,
    /// The other rows hidden with their eye: a setup's stock and the groups (the parts, a
    /// setup, its properties, its operations), by row label ("Stock of top", "Parts of the
    /// job"). The same view state: a group hidden hides what is under it in the view, and
    /// each row under it keeps its own eye. The move classes the 3D view's colour key hides
    /// are kept here too ("Rapid moves", M2i.2, [`crate::basics::class_key`]).
    pub hidden_rows: std::collections::BTreeSet<String>,
    /// What `toolpath.plans` said of each setup whose program is not current (M2g.3), by setup
    /// id ([`Shell::ask_plans`]).
    pub plans: BTreeMap<String, Plans>,
    /// The selection the job tree showed last frame: a new one is scrolled into view.
    pub tree_shown: Selection,
    /// The job tree's row that takes the keyboard focus (its one Tab stop), as last drawn
    /// (M2b.24).
    pub tree_focus: Option<egui::Id>,
    /// The tree's row takes the focus when next drawn (after Delete removed the focused node).
    pub tree_take_focus: bool,
    /// Enter on a row of the tree: the inspector's first field or button takes the focus when
    /// next drawn.
    pub focus_inspector: bool,
    /// The ribbon's *Align* (M2h.9): the part inspector's *Align with stock* is scrolled to and
    /// takes the focus when next drawn.
    pub focus_align: bool,
    /// The new operation's editor opened by a preset (M5.8: a flat-bottom carving's floor
    /// pockets): its starting value and the operation it goes before. Any other selection drops
    /// it.
    pub new_op_preset: Option<crate::editors::floor_clearing::NewOpPreset>,
    /// The operation whose *Copy to setup…* prompt is open (M2l.16, `crate::op_copy`).
    pub copy_op: Option<String>,
    /// The chip-load helper's prompt while it is open (M2l.19, `editors::chip_load`).
    pub chip_load: Option<crate::editors::chip_load::Prompt>,
}

pub(crate) fn location_text(l: &Location) -> String {
    match l {
        Location::Param { pointer } => format!("params {pointer}"),
        Location::File {
            path,
            pointer,
            line,
            column,
        } => match (pointer, line, column) {
            (Some(p), _, _) => format!("{path} {p}"),
            (_, Some(l), Some(c)) => format!("{path}:{l}:{c}"),
            (_, Some(l), None) => format!("{path}:{l}"),
            _ => path.clone(),
        },
        Location::Op { op_id } => format!("operation {op_id}"),
        Location::Point { at } => format!("({}, {}, {})", at[0], at[1], at[2]),
        Location::GcodeLine { line } => format!("G-code line {line}"),
        Location::Job { pointer, .. } => format!("job {pointer}"),
        Location::Curves { part, curves, at } => {
            let list: Vec<String> = curves.iter().map(ToString::to_string).collect();
            let mut text = format!("curves {}", list.join(", "));
            if let Some(part) = part {
                text.push_str(&format!(" of part {part}"));
            }
            if let Some(at) = at {
                text.push_str(&format!(" at ({}, {}, {})", at[0], at[1], at[2]));
            }
            text
        }
    }
}

/// Is everything `op` (setup `s`, run-order index `o`) depends on the same in both jobs?
fn same_inputs(snapshot: &Value, current: &Value, setup_id: &str, op_id: &str) -> bool {
    let setup_of = |j: &Value| -> Option<Value> {
        j["setups"]
            .as_array()?
            .iter()
            .find(|s| s["id"] == setup_id)
            .cloned()
    };
    let (Some(a), Some(b)) = (setup_of(snapshot), setup_of(current)) else {
        return false;
    };
    let without_ops = |s: &Value| {
        let mut s = s.clone();
        if let Some(m) = s.as_object_mut() {
            m.remove("operations");
        }
        s
    };
    if snapshot["machine"] != current["machine"]
        || snapshot["parts"] != current["parts"]
        || without_ops(&a) != without_ops(&b)
    {
        return false;
    }
    let (Some(ops_a), Some(ops_b)) = (a["operations"].as_array(), b["operations"].as_array())
    else {
        return false;
    };
    let Some(o) = ops_b.iter().position(|x| x["id"] == op_id) else {
        return false;
    };
    let (Some(prefix_a), Some(prefix_b)) = (ops_a.get(..=o), ops_b.get(..=o)) else {
        return false;
    };
    if prefix_a != prefix_b {
        return false;
    }
    let tool_of = |j: &Value| -> Option<Value> {
        let id = ops_b.get(o)?["tool"].as_str()?;
        j["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
    };
    tool_of(snapshot) == tool_of(current)
}

impl Shell {
    /// Runs a command of the action under way ([`Shell::begin`]); its error, warnings and
    /// notes go to the Messages tab.
    pub(crate) fn act(&mut self, id: &str, params: Value) -> Option<Value> {
        match self.call(id, params) {
            Ok(v) => {
                self.msgs.diagnostics(&v, id);
                Some(v)
            }
            Err(e) => {
                self.msgs.error(&e, id);
                None
            }
        }
    }

    /// Runs a command that may change the job, then reads the job again.
    pub(crate) fn edit(&mut self, id: &str, params: Value) -> Option<Value> {
        let r = self.act(id, params);
        if r.is_some() {
            self.refresh();
        }
        r
    }

    /// Reads the open job (`job.get`) and everything shown from it.
    pub(crate) fn refresh(&mut self) {
        let job = self.read_job();
        self.refresh_from(job);
    }

    /// The open job as `job.get` reads it; `None` when none is open.
    fn read_job(&mut self) -> Option<JobState> {
        let got = self.call("job.get", json!({}));
        match got {
            Ok(v) => {
                let v = &v["value"];
                let summaries = |list: &Value| -> Vec<String> {
                    list.as_array()
                        .map(|a| {
                            a.iter()
                                .map(|e| e["summary"].as_str().unwrap_or_default().to_owned())
                                .collect()
                        })
                        .unwrap_or_default()
                };
                Some(JobState {
                    job: v["job"].clone(),
                    path: v["path"].as_str().map(str::to_owned),
                    modified: v["modified"].as_bool().unwrap_or(false),
                    undo: summaries(&v["undo"]),
                    redo: summaries(&v["redo"]),
                })
            }
            Err(e) => {
                if e.code != pathcraft_engine::code::NO_OPEN_JOB {
                    self.msgs.error(&e, "job.get");
                }
                None
            }
        }
    }

    /// Everything shown from the open job `job` (as [`Shell::refresh`] read it, or `None` once
    /// `job.close` closed it, which needs no `job.get` to know).
    pub(crate) fn refresh_from(&mut self, job: Option<JobState>) {
        self.view_stale = true;
        // Autosave (M2i.10) writes the job once its interval has passed, or removes its file.
        self.autosave_changed();
        self.ws.job = job;
        // What the Tool choice offers follows the job's libraries (M2i.8).
        self.update_offered();
        // The setup selector and the selection follow the job.
        self.setups = self
            .ws
            .job
            .as_ref()
            .map(|j| j.ids("setups"))
            .unwrap_or_default();
        if !self.setup.as_ref().is_some_and(|s| self.setups.contains(s)) {
            self.setup = self.setups.first().cloned();
        }
        let gone = match (&self.ws.selection, &self.ws.job) {
            (Selection::Op(id) | Selection::NewInlay(id), Some(j)) => j.find_op(id).is_none(),
            (Selection::Part(id), Some(j)) => j.position("parts", id).is_none(),
            (Selection::Tool(id), Some(j)) => j.position("tools", id).is_none(),
            (Selection::Laser(id), Some(j)) => j.position("lasers", id).is_none(),
            (
                Selection::Setup(id)
                | Selection::SetupItem(id, _)
                | Selection::Group(id, _)
                | Selection::Program(id)
                | Selection::Nest(id),
                Some(j),
            ) => j.setup_index(id).is_none(),
            (
                Selection::NewOp(_)
                | Selection::NewSetup
                | Selection::NewTool
                | Selection::NewLaser
                | Selection::Machine
                | Selection::Tools
                | Selection::Parts,
                Some(_),
            ) => false,
            // A group of tools goes with its last tool, and a library's with its name.
            (Selection::ToolGroup(group), Some(j)) => {
                let named = j.job["libraries"]
                    .as_array()
                    .is_some_and(|l| l.iter().any(|n| n.as_str() == group.as_deref()));
                let used = j.job["tools"]
                    .as_array()
                    .is_some_and(|t| t.iter().any(|t| t["library"].as_str() == group.as_deref()));
                !(used || (group.is_some() && named))
            }
            // A placeholder of a setup goes with the setup; the others give way to the node in
            // their place when their step is done (`Shell::settle_todo`).
            (Selection::Todo(t), Some(j)) => t.setup().is_some_and(|s| j.setup_index(s).is_none()),
            (Selection::None, _) => false,
            (_, None) => true,
        };
        if gone {
            self.ws.selection = Selection::None;
        }
        self.settle_quiet();
        self.ask_plans();
    }

    /// Asks the engine, for every setup calculated whose program is no longer current, which
    /// operations the next calculation plans again (M2g.3, `toolpath.plans`, a read): once per
    /// version of the job. A setup current or never calculated needs no answer.
    pub(crate) fn ask_plans(&mut self) {
        let Some(job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            self.ws.plans.clear();
            return;
        };
        let stale: Vec<String> = (self.setups.iter())
            .filter(|s| self.ws.calcs.contains_key(*s) && !self.calc_current(s))
            .cloned()
            .collect();
        self.ws.plans.retain(|s, _| stale.contains(s));
        for setup in stale {
            if self.ws.plans.get(&setup).is_some_and(|p| p.job == job) {
                continue;
            }
            let got = self.call(
                crate::actions::PLANS,
                json!({ "session": true, "setup": setup }),
            );
            let to_plan = got.ok().and_then(|v| {
                (v["value"]["operations"].as_array()).map(|ops| {
                    ops.iter()
                        .filter(|o| o["state"] == "to_plan")
                        .filter_map(|o| o["id"].as_str().map(str::to_owned))
                        .collect()
                })
            });
            self.ws.plans.insert(
                setup,
                Plans {
                    job: job.clone(),
                    to_plan,
                },
            );
        }
    }

    /// Whether the engine said operation `op` of `setup` keeps its plan for the job as it is
    /// (M2g.3); `None` when it was not asked for this job or could not say.
    fn plan_held(&self, setup: &str, op: &str) -> Option<bool> {
        // A program calculated since the answer is current: every plan is its own.
        if self.calc_current(setup) {
            return None;
        }
        let j = self.ws.job.as_ref()?;
        let p = self.ws.plans.get(setup).filter(|p| p.job == j.job)?;
        Some(!p.to_plan.as_ref()?.contains(op))
    }

    /// Whether the job shows its setup quietly (M2c.10, owner review 2, point 2): it has one
    /// setup, or none yet, and no second is being added. A quiet job looks like a job without
    /// the setup concept: the setup's properties, operations and program are top-level nodes
    /// of the job tree, and no button, heading or tooltip but the Job tab's *Add setup* says
    /// "setup". The setup stays in the job, tool axis and all; only its
    /// display is quiet.
    pub fn quiet_setup(&self) -> bool {
        let adding = usize::from(self.ws.selection == Selection::NewSetup);
        self.setups.len().saturating_add(adding) <= 1
    }

    /// How a sentence names setup `id`'s program: "setup top", or "the program" while the
    /// setup is quiet ([`Shell::quiet_setup`]).
    pub(crate) fn setup_words(&self, id: &str) -> String {
        if self.quiet_setup() {
            "the program".to_owned()
        } else {
            format!("setup {id}")
        }
    }

    /// " of setup top" after a thing of setup `id` in a sentence ("the stock of setup top"),
    /// or nothing while the setup is quiet ([`Shell::quiet_setup`]).
    pub(crate) fn of_setup(&self, id: &str) -> String {
        if self.quiet_setup() {
            String::new()
        } else {
            format!(" of setup {id}")
        }
    }

    /// The selection on no hidden node (M2c.10): while the setup is quiet its own row is not
    /// shown, so the setup's node gives way to its properties group, whose row selects the
    /// same editor.
    pub(crate) fn settle_quiet(&mut self) {
        if let Selection::Setup(id) = &self.ws.selection
            && self.quiet_setup()
        {
            self.ws.selection = Selection::Group(id.clone(), SetupGroup::Properties);
        }
    }

    /// Selects `sel` (a node of the job tree, or an item to add): the inspector shows it, and
    /// a setup, an item of it, its program or an operation of it makes that setup the active
    /// one (D56: the tree is the setup selector).
    pub(crate) fn select(&mut self, sel: Selection) {
        self.ws.new_op_preset = None;
        if let Some(s) = sel.setup(self.ws.job.as_ref()) {
            self.setup = Some(s.to_owned());
        }
        if let Selection::SetupItem(s, item) = &sel {
            // The setup's editor scrolls to the item's field (and opens Advanced for it).
            self.ws.focus = Some(Focus {
                editor: format!("setup:{s}"),
                pointer: item.pointer().to_owned(),
                note: String::new(),
                reveal: true,
            });
        }
        if let Selection::Todo(t) = &sel {
            // A placeholder shows where its step is done: the ribbon tab for it (M2b.18). It
            // runs nothing.
            if let Some(tab) = t.tab() {
                self.ribbon = tab;
            }
        }
        // A new item's editor, or where a placeholder's step is done, opens the inspector it is
        // shown in (M2b.9).
        if matches!(
            sel,
            Selection::NewSetup
                | Selection::NewOp(_)
                | Selection::NewTool
                | Selection::NewLaser
                | Selection::Todo(_)
        ) {
            self.expand(crate::panels::Pane::Inspector);
        }
        self.ws.selection = sel;
        self.settle_quiet();
        self.repaint = true;
    }

    /// A click into empty space (the job tree beside its rows, the 3D view where it picks
    /// nothing) or Escape in the tree (M2c.11): the Job is selected (no other node, M2f.3), and
    /// the inspector shows the job's own editor. The active setup stays (the 3D view keeps showing it), and so does a new
    /// item's editor, which only its Add or Cancel closes (owner review 2, point 5). It runs
    /// nothing.
    pub(crate) fn select_nothing(&mut self) {
        if matches!(
            self.ws.selection,
            Selection::None
                | Selection::NewSetup
                | Selection::NewOp(_)
                | Selection::NewTool
                | Selection::NewLaser
        ) {
            return;
        }
        self.select(Selection::None);
    }

    /// The selected setup's index in the open job.
    pub(crate) fn setup_index(&self) -> Option<usize> {
        let j = self.ws.job.as_ref()?;
        j.setup_index(self.setup.as_deref()?)
    }

    /// Calculates setups (`job.run` on the session's job: generate, post and verify, never one
    /// without the others) and records each outcome. The commands run off the UI thread where
    /// the front end has a worker ([`crate::busy`]); the outcome is recorded when each is done.
    pub(crate) fn calculate(&mut self, setups: Vec<String>) {
        self.calculate_then(setups, None);
    }

    /// [`Shell::calculate`], then the export the prompt asked for (D61), once it is done.
    pub(crate) fn calculate_then(&mut self, setups: Vec<String>, then: Option<crate::export::Ask>) {
        let total = setups.len();
        let next = self.calc_next(Calculation {
            queue: setups.into(),
            total,
            then,
            at: None,
        });
        self.drive(next);
    }

    /// The next setup's `job.run`, or the end of the calculation.
    fn calc_next(&mut self, mut c: Calculation) -> Next {
        let Some(id) = c.queue.pop_front() else {
            self.view_stale = true;
            // The playback showed the program before this calculation.
            self.view.clear_playback();
            return c.then.map_or(Next::Done, Next::Export);
        };
        self.begin(crate::messages::Scope::Calc(id.clone()));
        let Some(snapshot) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return c.then.map_or(Next::Done, Next::Export);
        };
        let done = c.total.saturating_sub(c.queue.len());
        // The owner's words for it (2026-11-11): "Calculating toolpaths…".
        let mut doing = format!("Calculating toolpaths{}", self.of_setup(&id));
        if c.total > 1 {
            doing.push_str(&format!(" ({done} of {})", c.total));
        }
        let params = json!({ "session": true, "setup": id });
        c.at = Some(Calculating {
            id,
            snapshot,
            doing: doing.clone(),
            stage: Stage::Run,
            outcome: Ok(Value::Null),
            report: None,
            ops: None,
            diagnostics: Vec::new(),
            error: None,
            failed: None,
        });
        Next::Run(Run {
            id: "job.run".to_owned(),
            params,
            doing,
            then: Task::Calc(Box::new(c)),
        })
    }

    /// Applies a result of the calculation under way; what runs next.
    pub(crate) fn calc_resume(
        &mut self,
        mut c: Calculation,
        result: Result<Value, CommandError>,
    ) -> Next {
        let Some(mut at) = c.at.take() else {
            return self.calc_next(c);
        };
        match at.stage {
            Stage::Run => match result {
                Ok(v) => {
                    at.report = Some(v["value"]["report"].clone());
                    // The lines each operation wrote, which name the operation of a finding.
                    at.ops = Some(v["value"]["ops"].clone());
                    at.diagnostics = v["diagnostics"].as_array().cloned().unwrap_or_default();
                    at.outcome = Ok(v["value"].clone());
                }
                Err(e) => {
                    if e.code == VERIFICATION_FAILED {
                        // The findings are the Verify tab's; the message points there.
                        let summary = CommandError::new(&e.code, e.message.clone());
                        self.msgs.error(&summary, "job.run");
                    } else {
                        self.msgs.error(&e, "job.run");
                    }
                    at.diagnostics = e
                        .diagnostics
                        .iter()
                        .filter_map(|d| serde_json::to_value(d).ok())
                        .collect();
                    at.outcome = Err((e.code.clone(), e.message.clone()));
                    if e.code == VERIFICATION_FAILED {
                        // job.run hands out no text and no report of a program the oracle
                        // failed; sim.render_png reports on failing programs too, with the
                        // point of each finding (M2.5, click-to-locate), from the run job.run
                        // judged, which the engine keeps (M2e.11): nothing runs twice.
                        let params = json!({ "session": true, "setup": at.id, "size": 1 });
                        at.stage = Stage::Render;
                        return calc_step(c, at, "sim.render_png", params);
                    }
                    at.error = Some(json!({
                        "code": e.code,
                        "message": e.message,
                        "location": e.location,
                    }));
                }
            },
            Stage::Render => {
                if let Ok(r) = result {
                    at.report = Some(r["value"]["report"].clone());
                    at.ops = Some(r["value"]["ops"].clone());
                    at.diagnostics = r["diagnostics"].as_array().cloned().unwrap_or_default();
                }
                // The failing program for the 3D view (M2b.13): job.run kept it for playback,
                // sim.stock reads it, the path as the oracle read it and its final stock, as
                // Simulate would.
                let params = json!({
                    "session": true,
                    "setup": at.id,
                    "max_cells": crate::view3d::playback::VIEW_MAX_CELLS,
                });
                at.stage = Stage::Stock;
                return calc_step(c, at, "sim.stock", params);
            }
            Stage::Stock => {
                at.failed = Some(
                    crate::view3d::failed::FailedProgram::from_result(&result)
                        .map(std::sync::Arc::new),
                );
            }
        }
        self.calc_done(at);
        self.calc_next(c)
    }

    /// A calculation whose command was cancelled, or not started after a cancel
    /// ([`Shell::cancelled`]): the setups not calculated keep their last calculation and the
    /// session its programs; a setup whose `job.run` was done before the cancel (its
    /// verification failed, and the failing program was being loaded for the 3D view) is
    /// recorded as calculated, without the program in the view; setups calculated before stay.
    pub(crate) fn calc_cancelled(&mut self, mut c: Calculation) {
        let mut not: Vec<String> = Vec::new();
        let mut shown_without_view = None;
        if let Some(at) = c.at.take() {
            match at.stage {
                Stage::Run => not.push(at.id),
                Stage::Render | Stage::Stock => {
                    shown_without_view = Some(at.id.clone());
                    self.calc_done(at);
                }
            }
        }
        not.extend(c.queue.drain(..));
        if not.len() < c.total {
            // Something was calculated: the view shows it.
            self.view_stale = true;
            self.view.clear_playback();
        }
        let mut text = match not.as_slice() {
            [] => "Calculation cancelled".to_owned(),
            [one] => format!(
                "Calculation cancelled: {} is as it was",
                self.setup_words(one)
            ),
            many => format!(
                "Calculation cancelled: setups {} are as they were",
                many.join(", ")
            ),
        };
        if let Some(id) = shown_without_view {
            text.push_str(&format!(
                "; {} failed its verification, and the 3D view does not show the failing \
                 program",
                self.setup_words(&id)
            ));
        }
        if c.then.is_some() {
            text.push_str("; the export did not start");
        }
        self.cancel_note(text);
    }

    /// Records the outcome of one setup's calculation.
    fn calc_done(&mut self, at: Calculating) {
        let Calculating {
            id,
            snapshot,
            outcome,
            report,
            ops,
            diagnostics,
            error,
            failed,
            ..
        } = at;
        let report = crate::findings::build(
            &snapshot,
            report.as_ref(),
            ops.as_ref(),
            &diagnostics,
            error.as_ref(),
        );
        // A blocking finding of the active setup opens the collapsed bottom panel on the
        // Verify tab (M2b.9, D55).
        if report.count(crate::findings::Level::Block) > 0 && self.setup.as_ref() == Some(&id) {
            self.panes.open_on = Some(crate::BottomTab::Verify);
        }
        let calc = Calc {
            snapshot,
            outcome,
            report,
            failed,
        };
        // The Verify tab's words for the same state (D57).
        self.ws.last_result = Some(format!(
            "{} {}",
            self.setup_words(&id),
            calc.verdict().words()
        ));
        self.ws.plans.remove(&id);
        if self.ws.calcs.insert(id.clone(), calc).is_none() {
            self.ws.fit_pending.insert(id);
        }
    }

    /// The verdict on `setup`'s last calculation while the job is, for that setup, the one it
    /// calculated; `None` otherwise.
    pub fn verdict(&self, setup: &str) -> Option<crate::findings::Verdict> {
        if !self.calc_current(setup) {
            return None;
        }
        self.ws.calcs.get(setup).map(Calc::verdict)
    }

    /// The colour of the job's verdicts: the worst over its setups whose calculation is
    /// current, `Ok` when there is none.
    pub(crate) fn job_verdict(&self) -> crate::theme::Severity {
        use crate::theme::Severity;
        let worst = self
            .setups
            .iter()
            .filter_map(|s| self.verdict(s))
            .map(|v| match v.severity() {
                Severity::Error => 2,
                Severity::Warning => 1,
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        match worst {
            2 => Severity::Error,
            1 => Severity::Warning,
            _ => Severity::Ok,
        }
    }

    /// The status of operation `id` of the open job; `None` when there is no such operation.
    pub fn op_status(&self, id: &str) -> Option<OpStatus> {
        let j = self.ws.job.as_ref()?;
        let (s, o) = j.find_op(id)?;
        let op = j.ops(s).get(o)?;
        if op["enabled"] == false {
            return Some(OpStatus::Disabled);
        }
        let setup_id = j.setups().get(s)?["id"].as_str()?;
        let Some(calc) = self.ws.calcs.get(setup_id) else {
            return Some(OpStatus::OutOfDate);
        };
        // Out of date only when its plan changed (M2g.3): what the engine said, else the job's
        // own comparison (the operation, those before it, its setup, parts, machine and tool).
        let held = self
            .plan_held(setup_id, id)
            .unwrap_or_else(|| same_inputs(&calc.snapshot, &j.job, setup_id, id));
        if !held {
            return Some(OpStatus::OutOfDate);
        }
        Some(match &calc.outcome {
            Ok(_) => OpStatus::Verified,
            // The failure on the operations it is in (M2b.18): those whose lines hold a listed
            // blocking finding, or that the error points at (M2b.12's grouping by operation).
            // A failure that points at no operation stays on all of them.
            Err((code, _)) => {
                let blocking = calc.report.blocking_ops();
                if blocking.is_empty() || blocking.contains(id) {
                    OpStatus::Failed(code.clone())
                } else {
                    OpStatus::NotVerified(code.clone())
                }
            }
        })
    }

    /// The kinds of blocking finding listed in operation `id`'s lines by its setup's last
    /// calculation, with how many of each, in the Verify tab's order; empty while the
    /// operation is not failed.
    pub fn op_blocking(&self, id: &str) -> Vec<(String, u64)> {
        if !matches!(self.op_status(id), Some(OpStatus::Failed(_))) {
            return Vec::new();
        }
        let Some(j) = &self.ws.job else {
            return Vec::new();
        };
        let Some(setup) = j
            .find_op(id)
            .and_then(|(s, _)| j.setups().get(s)?["id"].as_str())
        else {
            return Vec::new();
        };
        let Some(calc) = self.ws.calcs.get(setup) else {
            return Vec::new();
        };
        calc.report
            .groups()
            .into_iter()
            .filter(|g| g.level == crate::findings::Level::Block && g.op.as_deref() == Some(id))
            .map(|g| (g.code.clone(), g.count()))
            .collect()
    }

    /// Enabled operations of the open job that are not verified, and all enabled ones.
    pub fn out_of_date(&self) -> (usize, usize) {
        let Some(j) = &self.ws.job else {
            return (0, 0);
        };
        let mut stale = 0;
        let mut all = 0;
        for s in 0..j.setups().len() {
            for op in j.ops(s) {
                let Some(id) = op["id"].as_str() else {
                    continue;
                };
                match self.op_status(id) {
                    Some(OpStatus::Disabled) | None => {}
                    Some(OpStatus::Verified) => all += 1,
                    Some(_) => {
                        all += 1;
                        stale += 1;
                    }
                }
            }
        }
        (stale, all)
    }

    /// The setups whose program is to verify (M2g.3): every operation's plan as calculated,
    /// the program not.
    pub fn programs_to_verify(&self) -> usize {
        (self.setups.iter())
            .filter(|s| self.program_state(s) == crate::job_tree::ProgramState::ToVerify)
            .count()
    }

    /// Enabled operations whose last calculation failed, nothing changed since (M2b.13: the
    /// strip names them failed, not out of date).
    pub fn failed_ops(&self) -> usize {
        self.count_ops(|s| matches!(s, OpStatus::Failed(_)))
    }

    /// Enabled operations of a failed calculation that are not the failure, nothing changed
    /// since (M2b.18: the status bar names them not verified, neither failed nor out of date).
    pub fn not_verified_ops(&self) -> usize {
        self.count_ops(|s| matches!(s, OpStatus::NotVerified(_)))
    }

    fn count_ops(&self, f: impl Fn(&OpStatus) -> bool) -> usize {
        let Some(j) = &self.ws.job else {
            return 0;
        };
        (0..j.setups().len())
            .flat_map(|s| j.ops(s))
            .filter_map(|op| op["id"].as_str())
            .filter(|id| self.op_status(id).is_some_and(|s| f(&s)))
            .count()
    }

    /// The job status of the status bar (§9.1, M2f.1): operations that failed and operations out of date
    /// are counted apart.
    pub fn job_status(&self) -> String {
        let Some(j) = &self.ws.job else {
            return "Job status: no job open".to_owned();
        };
        let (stale, all) = self.out_of_date();
        let failed = self.failed_ops().min(stale);
        let unverified = self.not_verified_ops().min(stale - failed);
        let verify = self.programs_to_verify();
        let mut s = if all == 0 {
            "Job status: no operations".to_owned()
        } else if stale == 0 && verify > 0 {
            // Every plan as calculated, a program not (M2g.3).
            let programs = match (verify, self.quiet_setup()) {
                (_, true) => "the program".to_owned(),
                (1, false) => "1 program".to_owned(),
                (n, false) => format!("{n} programs"),
            };
            format!("Job status: all {all} operations up to date, {programs} to verify")
        } else if stale == 0 {
            format!("Job status: all {all} operations up to date")
        } else {
            // Failed first, then those of a failed program that are not the failure, then
            // those out of date (M2b.18).
            let counts = [
                (failed, "failed"),
                (unverified, "not verified"),
                (stale - failed - unverified, "out of date"),
            ];
            let parts: Vec<String> = counts
                .iter()
                .filter(|(n, _)| *n > 0)
                .enumerate()
                .map(|(i, (n, what))| match i {
                    0 => format!("{n} of {all} operations {what}"),
                    _ => format!("{n} {what}"),
                })
                .collect();
            format!("Job status: {}", parts.join(", "))
        };
        if let Some(r) = &self.ws.last_result {
            s.push_str(&format!(" · last result: {r}"));
        }
        if j.modified {
            s.push_str(" · unsaved");
        }
        s
    }

    /// The open job as `job.get` last returned it.
    pub fn job(&self) -> Option<&Value> {
        self.ws.job.as_ref().map(|j| &j.job)
    }

    pub fn selection(&self) -> &Selection {
        &self.ws.selection
    }

    /// The places in [`Shell::log`] of the checks an editor ran when the user left one of its
    /// fields (M2b.20): `job.validate`, sending no edit.
    pub fn checks_on_leave(&self) -> &[usize] {
        &self.ws.on_leave
    }

    /// The selected setup's id.
    pub fn selected_setup(&self) -> Option<&str> {
        self.setup.as_deref()
    }

    /// The last calculation of a setup: `job.run`'s value, or its error code and message (for
    /// the G-code and Verify tabs, M2.5).
    pub fn calculation(&self, setup: &str) -> Option<&Result<Value, (String, String)>> {
        self.ws.calcs.get(setup).map(|c| &c.outcome)
    }
}
