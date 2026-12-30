//! `machine.list`, `machine.get`, `machine.check`, `machine.add`, `machine.remove` and
//! `machine.dialects`: the
//! machine library the front end loaded (architecture §5, §9), and what a machine editor needs
//! of it.
//!
//! The library's files are the front end's: the engine reads none and writes none. An editor
//! reads a machine's definition with `machine.get`, checks an edited one with `machine.check`
//! (the format's validator and the dialects of this build, the checks a job's inline machine
//! gets), stores the text it returns itself, and hands the machine to the session with
//! `machine.add`, so that a job can name it at once.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::code;
use pathcraft_job::Axis;
use pathcraft_job::Machine;
use pathcraft_job::RotaryRange;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

pub struct List;
pub struct Get;
pub struct Check;
pub struct Add;
pub struct Remove;
pub struct Dialects;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {}

/// One machine axis.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AxisSummary {
    /// The axis letter (X, Y, Z, A, B, C).
    pub name: String,
    /// `linear` or `rotary`.
    pub kind: String,
    /// The direction it moves the tool relative to the workpiece (linear) or turns about
    /// (rotary), in machine coordinates.
    pub dir: [f64; 3],
    /// A linear axis's travel: from `min` to `max`, mm (absent for a rotary axis).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// A rotary axis's range, `[min, max]` in degrees; absent for a linear axis and for a
    /// rotary axis that turns without limit (`continuous`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_deg: Option<[f64; 2]>,
    /// A rotary axis that turns without limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continuous: bool,
    /// A rotary axis that turns the part (on the part side of the kinematic chain), which a
    /// setup can hold its part on (`workholding.rotary.joint`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub part_side: bool,
    /// A rotary unit that can be taken off the table (D44): a setup says whether it is mounted
    /// (`rotary_mounted`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removable: bool,
}

/// One machine of the library.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineSummary {
    pub id: String,
    pub name: String,
    /// The controller dialect its programs are posted for.
    pub dialect: String,
    /// Every axis, in the order of the machine file.
    pub axes: Vec<AxisSummary>,
    /// The kinds of head it carries (M2m.15): `spindle`, then `laser` when it has one.
    pub heads: Vec<String>,
    /// The spindle's slowest and fastest speed, rpm (M2l.19: what a feed estimate's speed is
    /// held within).
    pub min_rpm: f64,
    pub max_rpm: f64,
    /// The highest feed of cutting moves, mm/min (`feeds.max_cut`).
    pub max_cut: f64,
    /// The machine has a laser head (its definition has a `laser`), which laser operations
    /// need; absent when it has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub laser: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Where the front end found it: `builtin:machines/<file>` for the built-in library, else
    /// the machine file's path (absent when the front end does not say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The machine files of the same id it hides, lower in the lookup order (the user's
    /// configuration directory, the built-in library), nearest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<String>,
}

impl Command for List {
    const ID: &'static str = "machine.list";
    type Params = ListParams;
    type Output = Vec<MachineSummary>;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List the machines of the machine library, with their dialect and axes (a \
                      linear axis with its travel, a rotary one with its range and whether it turns the part)."
                .into(),
            body: "The library is what the front end loaded at start, sorted by id. An id is \
                   looked up in `--machines` or `$PATHCRAFT_MACHINES`, then in `machines/` of the \
                   user's configuration directory, then in the built-in library; `source` names \
                   the file a machine came from and `shadows` the files of the same id it hides. \
                   A job names its machine by one of these ids (`job.new`, or `/machine` with \
                   `job.edit`). Call it to choose a machine for a new job, or to see the travel \
                   a job's stock and fixtures must fit in: X, Y and Z travel are in mm, in \
                   machine coordinates. A rotary axis gives its range in degrees (none when \
                   continuous), `part_side` when it turns the part, which a setup's rotary \
                   workholding names, and `removable` when it is a unit a setup mounts or not \
                   (`rotary_mounted`, D44). `laser` says that the machine has a laser head, which \
                   laser operations need. The dialect is the controller's G-code dialect the post \
                   writes for and the oracle reads with."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "The library".into(),
                before: vec![],
                params: serde_json::json!({}),
                expect: Expect::Ok(Some(serde_json::json!([{
                    "id": "generic-grbl-300x300",
                    "name": "Generic GRBL router 300x300",
                    "dialect": "grbl-1.1",
                    "axes": [
                        { "name": "X", "kind": "linear", "dir": [1.0, 0.0, 0.0], "min": 0.0, "max": 300.0 },
                        { "name": "Y", "kind": "linear", "dir": [0.0, 1.0, 0.0], "min": 0.0, "max": 300.0 },
                        { "name": "Z", "kind": "linear", "dir": [0.0, 0.0, 1.0], "min": -80.0, "max": 0.0 }
                    ],
                    "heads": ["spindle"],
                    "min_rpm": 8000.0,
                    "max_rpm": 24000.0,
                    "max_cut": 4000.0,
                    "notes": "A generic 3-axis desktop router for tests and examples; not a product. Limits are typical values, check your machine."
                }]))),
            }],
        }
    }

    fn run(ctx: &mut Ctx, _: ListParams) -> Result<Output<Vec<MachineSummary>>, CommandError> {
        Ok(Output::new(
            ctx.machines.values().map(|m| summary(ctx, m)).collect(),
        ))
    }
}

/// `m` as `machine.list` shows it.
fn summary(ctx: &Ctx, m: &Machine) -> MachineSummary {
    let source = ctx.machine_sources.get(&m.id);
    MachineSummary {
        id: m.id.clone(),
        name: m.name.clone(),
        dialect: m.controller.dialect.clone(),
        axes: m
            .axes
            .iter()
            .map(|a| match a {
                Axis::Linear {
                    name,
                    dir,
                    min,
                    max,
                    ..
                } => AxisSummary {
                    name: name.clone(),
                    kind: "linear".to_owned(),
                    dir: *dir,
                    min: Some(*min),
                    max: Some(*max),
                    range_deg: None,
                    continuous: false,
                    part_side: false,
                    removable: false,
                },
                Axis::Rotary {
                    name,
                    dir,
                    range,
                    removable,
                    ..
                } => AxisSummary {
                    name: name.clone(),
                    kind: "rotary".to_owned(),
                    dir: *dir,
                    min: None,
                    max: None,
                    range_deg: match range {
                        RotaryRange::Limited { min, max } => Some([*min, *max]),
                        RotaryRange::Continuous(_) => None,
                    },
                    continuous: matches!(range, RotaryRange::Continuous(_)),
                    part_side: m.kinematics.part_side.contains(name),
                    removable: *removable,
                },
            })
            .collect(),
        heads: std::iter::once("spindle")
            .chain(m.laser.as_ref().map(|_| "laser"))
            .map(str::to_owned)
            .collect(),
        min_rpm: m.spindle.min_rpm,
        max_rpm: m.spindle.max_rpm,
        max_cut: m.feeds.max_cut,
        laser: m.laser.is_some(),
        notes: m.notes.clone(),
        source: source.map(|s| s.from.clone()),
        shadows: source.map(|s| s.shadows.clone()).unwrap_or_default(),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetParams {
    /// The machine's id, as `machine.list` gives it.
    pub id: String,
}

/// A machine of the library with its whole definition.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineOut {
    /// `pathcraft.machine/1`, as `schemas/pathcraft.machine-1.json` describes it.
    pub machine: Machine,
    /// Where the front end found it (as `machine.list`'s `source`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Command for Get {
    const ID: &'static str = "machine.get";
    type Params = GetParams;
    type Output = MachineOut;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Get a machine of the machine library with its whole definition \
                      (pathcraft.machine/1)."
                .into(),
            body: "`machine.list` gives each machine's id, dialect and axes; this gives every \
                   value of one: the axes with their feeds and accelerations, the kinematic \
                   chain, the feed limits, the spindle, the laser, the tool change, the \
                   controller and the work offsets it knows. Use it to see what limits a job \
                   on that machine, or as the start of a machine of your own: change the \
                   definition, give it an `id` of its own, and check it with `machine.check`.\n\n\
                   Errors: `unknown_reference`: no machine of that id; `machine.list` has the \
                   ids."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A library machine".into(),
                    before: vec![],
                    params: json!({ "id": "generic-grbl-300x300" }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "An id the library does not have".into(),
                    before: vec![],
                    params: json!({ "id": "no-such-machine" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: GetParams) -> Result<Output<MachineOut>, CommandError> {
        let Some(m) = ctx.machines.get(&p.id) else {
            return Err(CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!(
                    "no machine `{}` in the machine library (machine.list has the ids)",
                    p.id
                ),
            )
            .at(Location::Param {
                pointer: "/id".to_owned(),
            }));
        };
        Ok(Output::new(MachineOut {
            machine: m.clone(),
            source: ctx.machine_sources.get(&p.id).map(|s| s.from.clone()),
        }))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// The machine definition, as `machine.get` hands it out, edited.
    pub machine: Value,
}

/// A machine definition that passed every check.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineChecked {
    /// `pathcraft.machine/1`, as `schemas/pathcraft.machine-1.json` describes it.
    pub machine: Machine,
    /// The machine as a file: pretty JSON, keys in a fixed order, a final newline. A front end
    /// stores these bytes.
    pub text: String,
}

/// The machine of the `machine` param, checked: the format's validator, then the dialect
/// against the posts of this build. Every problem is at its place under `/machine`.
fn checked(machine: &Value) -> Result<Machine, CommandError> {
    let at = |pointer: &str| Location::Param {
        pointer: format!("/machine{pointer}"),
    };
    let invalid = |diagnostics: Vec<Diagnostic>| {
        let mut e = CommandError::new(
            code::INVALID_MACHINE,
            format!("the machine has {} problem(s)", diagnostics.len()),
        );
        e.location = diagnostics.first().and_then(|d| d.location.clone());
        e.diagnostics = diagnostics;
        e
    };
    let m = Machine::from_json(&machine.to_string()).map_err(|errs| {
        invalid(
            errs.iter()
                .map(|d| {
                    let place = match &d.location {
                        pathcraft_job::Location::Pointer(p) => at(p),
                        pathcraft_job::Location::Line { .. } => at(""),
                    };
                    Diagnostic::new(Severity::Error, d.code, d.message.clone(), Some(place))
                })
                .collect(),
        )
    })?;
    if pathcraft_post::dialects::by_id(&m.controller.dialect).is_none() {
        let known: Vec<&str> = pathcraft_post::dialects::all()
            .iter()
            .map(|d| d.id)
            .collect();
        return Err(invalid(vec![Diagnostic::new(
            Severity::Error,
            code::INVALID_VALUE,
            format!(
                "this build has no dialect `{}`; its dialects are {}",
                m.controller.dialect,
                known.join(", ")
            ),
            Some(at("/controller/dialect")),
        )]));
    }
    Ok(m)
}

fn example_machine() -> Value {
    json!({
        "schema": "pathcraft.machine/1",
        "id": "my-router",
        "name": "My router 400x300",
        "axes": [
            { "kind": "linear", "name": "X", "dir": [1, 0, 0], "min": 0, "max": 400, "max_feed": 4000, "max_accel": 400 },
            { "kind": "linear", "name": "Y", "dir": [0, 1, 0], "min": 0, "max": 300, "max_feed": 4000, "max_accel": 400 },
            { "kind": "linear", "name": "Z", "dir": [0, 0, 1], "min": -70, "max": 0, "max_feed": 800, "max_accel": 150 }
        ],
        "kinematics": { "part_side": [], "tool_side": ["X", "Y", "Z"] },
        "feeds": { "max_cut": 3000, "max_plunge": 600, "rapid_estimate": 4000 },
        "spindle": { "control": "pwm", "min_rpm": 8000, "max_rpm": 24000, "directions": ["cw"], "spinup_s": 3.0 },
        "tool_change": { "type": "manual", "procedure": "split_files" },
        "controller": { "dialect": "grbl-1.1", "arc_tolerance_mm": 0.002, "overrides": {} }
    })
}

fn example_with(edit: impl Fn(&mut Value)) -> Value {
    let mut m = example_machine();
    edit(&mut m);
    m
}

impl Command for Check {
    const ID: &'static str = "machine.check";
    type Params = CheckParams;
    type Output = MachineChecked;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Check a machine definition (pathcraft.machine/1) and get the text to \
                      store."
                .into(),
            body: "A front end checks a machine with this before it stores it in the machine \
                   library: every rule of the format (the axes and their travel, the kinematic \
                   chain, the feed limits, the spindle's range, the laser, the controller), the \
                   checks a job's inline machine gets, and that this build has a post for its \
                   dialect (`machine.dialects`). On success `text` is the file to write, as \
                   `machines/<id>.json` of the configuration directory to have the machine in \
                   every job; otherwise `invalid_machine` lists every problem at its place \
                   under `/machine`. Nothing is written and the session's library is not \
                   changed; `machine.add` does that.\n\n\
                   Errors: `invalid_machine`: fix each problem at the place it names and check \
                   again."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A router of one's own".into(),
                    before: vec![],
                    params: json!({ "machine": example_machine() }),
                    expect: Expect::Ok(None),
                },
                Example {
                    title: "A spindle whose lowest speed is above its highest".into(),
                    before: vec![],
                    params: json!({ "machine": example_with(|m| m["spindle"]["min_rpm"] = json!(30000)) }),
                    expect: Expect::Error(code::INVALID_MACHINE.into()),
                },
                Example {
                    title: "A dialect this build does not have".into(),
                    before: vec![],
                    params: json!({ "machine": example_with(|m| m["controller"]["dialect"] = json!("my-own")) }),
                    expect: Expect::Error(code::INVALID_MACHINE.into()),
                },
            ],
        }
    }

    fn run(_: &mut Ctx, p: CheckParams) -> Result<Output<MachineChecked>, CommandError> {
        let machine = checked(&p.machine)?;
        Ok(Output::new(MachineChecked {
            text: machine.to_json(),
            machine,
        }))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddParams {
    /// The machine definition, as `machine.check` passes it.
    pub machine: Value,
    /// Where the front end keeps it (the file it stored), for `machine.list`'s `source`.
    /// Default: not said.
    #[serde(default)]
    pub source: Option<String>,
}

impl Command for Add {
    const ID: &'static str = "machine.add";
    type Params = AddParams;
    type Output = MachineSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Add a machine to the session's machine library, or replace the one of \
                      its id."
                .into(),
            body: "The machine is checked as `machine.check` checks it and then is the \
                   library's machine of its id for the rest of the session: `machine.list` \
                   shows it, and a job names it (`job.new`, or `/machine` with `job.edit`). A \
                   job that names the id is planned, posted and verified with the new \
                   definition from its next run. Nothing is written: a front end that keeps \
                   the machine stores `machine.check`'s `text` itself and names the file as \
                   `source`; a machine added without one is gone when the session ends. A \
                   machine it replaces that came from another file is listed in `shadows`, as \
                   a file hidden by one earlier in the lookup order is.\n\n\
                   Errors: `invalid_machine`: fix each problem at the place it names; nothing \
                   was added."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A router of one's own, for this session".into(),
                    before: vec![],
                    params: json!({ "machine": example_machine() }),
                    expect: Expect::Ok(Some(json!({
                        "id": "my-router",
                        "name": "My router 400x300",
                        "dialect": "grbl-1.1",
                        "axes": [
                            { "name": "X", "kind": "linear", "dir": [1.0, 0.0, 0.0], "min": 0.0, "max": 400.0 },
                            { "name": "Y", "kind": "linear", "dir": [0.0, 1.0, 0.0], "min": 0.0, "max": 300.0 },
                            { "name": "Z", "kind": "linear", "dir": [0.0, 0.0, 1.0], "min": -70.0, "max": 0.0 }
                        ],
                        "heads": ["spindle"],
                        "min_rpm": 8000.0,
                        "max_rpm": 24000.0,
                        "max_cut": 3000.0
                    }))),
                },
                Example {
                    title: "A negative travel".into(),
                    before: vec![],
                    params: json!({ "machine": example_with(|m| m["axes"][0]["max"] = json!(-400)) }),
                    expect: Expect::Error(code::INVALID_MACHINE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: AddParams) -> Result<Output<MachineSummary>, CommandError> {
        let machine = checked(&p.machine)?;
        ctx.checkpoint()?;
        let old = ctx.machine_sources.remove(&machine.id);
        if let Some(from) = p.source {
            // The file it replaces, when that is another one, is hidden by this one.
            let mut shadows = Vec::new();
            if let Some(old) = old {
                if old.from != from {
                    shadows.push(old.from);
                }
                shadows.extend(old.shadows.into_iter().filter(|s| *s != from));
            }
            ctx.machine_sources
                .insert(machine.id.clone(), crate::MachineSource { from, shadows });
        }
        let id = machine.id.clone();
        ctx.machines.insert(id.clone(), machine);
        match ctx.machines.get(&id) {
            Some(m) => Ok(Output::new(summary(ctx, m))),
            None => Err(CommandError::new(
                code::INVALID_MACHINE,
                "the machine was not added",
            )),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveParams {
    /// The machine's id, as `machine.list` gives it.
    pub id: String,
}

/// A machine taken out of the session's library.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineRemoved {
    pub id: String,
    /// The file the front end had named for it (`machine.list`'s `source`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The files of the same id it hid. None of them is the library's machine of that id
    /// before the front end loads the library again (its next start).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<String>,
}

impl Command for Remove {
    const ID: &'static str = "machine.remove";
    type Params = RemoveParams;
    type Output = MachineRemoved;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Take a machine out of the session's machine library.".into(),
            body: "The machine is no machine of the library for the rest of the session: \
                   `machine.list` no longer shows it and no job can name it. Nothing is \
                   deleted: a front end that removes a machine for good takes its file away \
                   itself, or the machine is back with the next start. A machine that the job \
                   open in the session names is not removed, since that job could no longer \
                   be planned; point the job at another machine first (`/machine` with \
                   `job.edit`), or put the definition into the job. Files of the same id that \
                   the machine hid (`shadows`) do not take its place before the library is \
                   loaded again.\n\n\
                   Errors: `unknown_reference`: no machine of that id; `machine_in_use`: the \
                   open job names it."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    title: "A machine added for this session, removed again".into(),
                    before: vec![crate::Call {
                        command: "machine.add".into(),
                        params: json!({ "machine": example_machine() }),
                    }],
                    params: json!({ "id": "my-router" }),
                    expect: Expect::Ok(Some(json!({ "id": "my-router" }))),
                },
                Example {
                    title: "An id the library does not have".into(),
                    before: vec![],
                    params: json!({ "id": "no-such-machine" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: RemoveParams) -> Result<Output<MachineRemoved>, CommandError> {
        let at = Location::Param {
            pointer: "/id".to_owned(),
        };
        if !ctx.machines.contains_key(&p.id) {
            return Err(CommandError::new(
                code::UNKNOWN_REFERENCE,
                format!(
                    "no machine `{}` in the machine library (machine.list has the ids)",
                    p.id
                ),
            )
            .at(at));
        }
        let in_use = ctx.session.job.as_ref().is_some_and(|doc| {
            matches!(&doc.job().machine, pathcraft_job::MachineSel::Ref { id } if *id == p.id)
        });
        if in_use {
            return Err(CommandError::new(
                code::MACHINE_IN_USE,
                format!(
                    "the open job is on machine `{}`: choose another machine for it, or put \
                     the machine into the job, before the machine is removed",
                    p.id
                ),
            )
            .at(at));
        }
        ctx.checkpoint()?;
        ctx.machines.remove(&p.id);
        let source = ctx.machine_sources.remove(&p.id);
        let (source, shadows) = match source {
            Some(s) => (Some(s.from), s.shadows),
            None => (None, Vec::new()),
        };
        Ok(Output::new(MachineRemoved {
            id: p.id,
            source,
            shadows,
        }))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DialectsParams {}

/// One controller dialect of this build.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DialectSummary {
    /// The id a machine's `controller.dialect` holds.
    pub id: String,
    /// Whether its post writes laser programs (a machine's `laser` needs one).
    pub laser: bool,
    /// Whether its post writes rotary moves (a setup held on a rotary axis needs one).
    pub rotary: bool,
}

impl Command for Dialects {
    const ID: &'static str = "machine.dialects";
    type Params = DialectsParams;
    type Output = Vec<DialectSummary>;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "List the controller dialects this build writes and verifies G-code for."
                .into(),
            body: "A machine's `controller.dialect` holds one of these ids; the post writes \
                   its programs in that dialect and the oracle reads them back as that \
                   controller would. `laser` says whether the dialect has a laser mode, \
                   `rotary` whether it has verified rotary output; a job that needs one on a \
                   dialect without it is refused when it runs. Call it to choose the dialect \
                   of a machine definition (`machine.check`)."
                .into(),
            read_only: true,
            examples: vec![Example {
                title: "The dialects".into(),
                before: vec![],
                params: json!({}),
                expect: Expect::Ok(None),
            }],
        }
    }

    fn run(_: &mut Ctx, _: DialectsParams) -> Result<Output<Vec<DialectSummary>>, CommandError> {
        Ok(Output::new(
            pathcraft_post::dialects::all()
                .iter()
                .map(|d| DialectSummary {
                    id: d.id.to_owned(),
                    laser: d.laser.is_some(),
                    rotary: d.rotary.is_some(),
                })
                .collect(),
        ))
    }
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
