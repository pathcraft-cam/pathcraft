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
}

/// An operation's state in the list (§9.1: verified or out of date).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpStatus {
    /// Calculated and verified, and nothing it depends on changed since.
    Verified,
    /// Its last calculation failed (the error code), and nothing changed since.
    Failed(String),
    /// Never calculated, or changed since.
    OutOfDate,
    /// Switched off; it is not calculated.
    Disabled,
}

impl OpStatus {
    pub fn label(&self) -> String {
        match self {
            OpStatus::Verified => "verified".to_owned(),
            OpStatus::Failed(code) => format!("failed: {code}"),
            OpStatus::OutOfDate => "out of date".to_owned(),
            OpStatus::Disabled => "disabled".to_owned(),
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
    /// The user's tool library (M2b.25).
    Library,
    /// A tool of the user's library, by id.
    LibraryTool(String),
    /// The job's parts.
    Parts,
    Part(String),
    /// A setup, by id; selecting it makes it the active setup.
    Setup(String),
    /// One aspect of a setup (its stock, origin, workholding or clearance): the setup's
    /// editor, scrolled to it.
    SetupItem(String, SetupItem),
    /// A new setup, not yet added.
    NewSetup,
    Op(String),
    /// A new operation of this kind (`facing`, `profile`, `pocket`, `drill`), not yet added.
    NewOp(String),
    /// The calculated program of a setup (its G-code and its export state).
    Program(String),
}

/// What a setup holds besides its operations, each a node under it in the job tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupItem {
    Stock,
    Origin,
    Workholding,
    Clearance,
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
            Selection::Setup(s) | Selection::SetupItem(s, _) | Selection::Program(s) => Some(s),
            Selection::Op(id) => {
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
    pub last_result: Option<String>,
    pub selection: Selection,
    pub forms: BTreeMap<String, Form>,
    pub focus: Option<Focus>,
    // Ribbon inputs.
    pub file_path: String,
    pub discard: bool,
    pub new_machine: String,
    pub new_name: String,
    pub import_path: String,
    pub import_inch: bool,
    /// The job tree's nodes the user folded or unfolded from how they start (M2b.17: the tool
    /// library starts folded, the rest unfolded), by their row labels.
    pub fold_toggled: std::collections::BTreeSet<String>,
    /// The selection the job tree showed last frame: a new one is scrolled into view.
    pub tree_shown: Selection,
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
        Location::Job { pointer } => format!("job {pointer}"),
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
        self.view_stale = true;
        let got = self.call("job.get", json!({}));
        self.ws.job = match got {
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
        };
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
            (Selection::Op(id), Some(j)) => j.find_op(id).is_none(),
            (Selection::Part(id), Some(j)) => j.position("parts", id).is_none(),
            (Selection::Tool(id), Some(j)) => j.position("tools", id).is_none(),
            (
                Selection::Setup(id) | Selection::SetupItem(id, _) | Selection::Program(id),
                Some(j),
            ) => j.setup_index(id).is_none(),
            (Selection::LibraryTool(id), Some(_)) => self.library.tool(id).is_none(),
            (
                Selection::NewOp(_)
                | Selection::NewSetup
                | Selection::NewTool
                | Selection::Machine
                | Selection::Tools
                | Selection::Library
                | Selection::Parts,
                Some(_),
            ) => false,
            (Selection::None, _) => false,
            (_, None) => true,
        };
        if gone {
            self.ws.selection = Selection::None;
        }
    }

    /// Selects `sel` (a node of the job tree, or an item to add): the inspector shows it, and
    /// a setup, an item of it, its program or an operation of it makes that setup the active
    /// one (D56: the tree is the setup selector).
    pub(crate) fn select(&mut self, sel: Selection) {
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
        // A new item's editor opens the inspector it is shown in (M2b.9).
        if matches!(
            sel,
            Selection::NewSetup | Selection::NewOp(_) | Selection::NewTool
        ) {
            self.expand(crate::panels::Pane::Inspector);
        }
        self.ws.selection = sel;
        self.repaint = true;
    }

    /// The selected setup's index in the open job.
    pub(crate) fn setup_index(&self) -> Option<usize> {
        let j = self.ws.job.as_ref()?;
        j.setup_index(self.setup.as_deref()?)
    }

    /// Calculates setups (`job.run` on the session's job: generate, post and verify, never one
    /// without the others) and records each outcome.
    pub(crate) fn calculate(&mut self, setups: Vec<String>) {
        for id in setups {
            self.begin(crate::messages::Scope::Calc(id.clone()));
            let Some(snapshot) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
                return;
            };
            let mut report = None;
            let mut diagnostics: Vec<Value>;
            let mut error = None;
            let outcome = match self.call("job.run", json!({ "session": true, "setup": id })) {
                Ok(v) => {
                    self.ws.last_result = Some(format!("setup {id}: verified"));
                    report = Some(v["value"]["report"].clone());
                    diagnostics = v["diagnostics"].as_array().cloned().unwrap_or_default();
                    Ok(v["value"].clone())
                }
                Err(e) => {
                    self.ws.last_result = Some(format!("setup {id}: failed ({})", e.code));
                    if e.code == VERIFICATION_FAILED {
                        // The findings are the Verify tab's; the message points there.
                        let summary = CommandError::new(&e.code, e.message.clone());
                        self.msgs.error(&summary, "job.run");
                    } else {
                        self.msgs.error(&e, "job.run");
                    }
                    diagnostics = e
                        .diagnostics
                        .iter()
                        .filter_map(|d| serde_json::to_value(d).ok())
                        .collect();
                    if e.code == VERIFICATION_FAILED {
                        // job.run hands out no text and no report of a program the oracle
                        // failed; sim.render_png runs the same pipeline and reports on failing
                        // programs too, with the point of each finding (M2.5, click-to-locate).
                        let p = json!({ "session": true, "setup": id, "size": 1 });
                        if let Ok(r) = self.call("sim.render_png", p) {
                            report = Some(r["value"]["report"].clone());
                            diagnostics = r["diagnostics"].as_array().cloned().unwrap_or_default();
                        }
                    } else {
                        error = Some(json!({
                            "code": e.code,
                            "message": e.message,
                            "location": e.location,
                        }));
                    }
                    Err((e.code, e.message))
                }
            };
            let report =
                crate::findings::build(&snapshot, report.as_ref(), &diagnostics, error.as_ref());
            // A blocking finding of the active setup opens the collapsed bottom panel on the
            // Verify tab (M2b.9, D55).
            if report.count(crate::findings::Level::Block) > 0 && self.setup.as_ref() == Some(&id) {
                self.panes.open_on = Some(crate::BottomTab::Verify);
            }
            self.ws.calcs.insert(
                id,
                Calc {
                    snapshot,
                    outcome,
                    report,
                },
            );
        }
        self.view_stale = true;
        // The playback showed the program before this calculation.
        self.view.clear_playback();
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
        if !same_inputs(&calc.snapshot, &j.job, setup_id, id) {
            return Some(OpStatus::OutOfDate);
        }
        Some(match &calc.outcome {
            Ok(_) => OpStatus::Verified,
            Err((code, _)) => OpStatus::Failed(code.clone()),
        })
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

    /// The job status of the strip (§9.1).
    pub fn job_status(&self) -> String {
        let Some(j) = &self.ws.job else {
            return "Job status: no job open".to_owned();
        };
        let (stale, all) = self.out_of_date();
        let mut s = if all == 0 {
            "Job status: no operations".to_owned()
        } else if stale == 0 {
            format!("Job status: all {all} operations verified")
        } else {
            format!("Job status: {stale} of {all} operations out of date")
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
