//! `job.nest` (M5.19): a setup's instances packed onto its stock and their placements stored as
//! one edit (`pathcraft_nest`, architecture §3 "Nesting").
//!
//! **What is packed.** The setup's parts: every part an operation of the setup machines, every
//! part with instances in it, and every part `parts` names. Each gets `copies` instances when
//! `parts` names it, else as many as it has, else one. Existing instances keep their ids (the
//! first ones of a part, in their order); new ones are `<part>-<n>`, the first free n. A part
//! the setup machines that `parts` gives 0 copies is not on the sheet as instances: it is
//! machined where it lies (`fixed` in the result), its box (grown as a fixture's) is a hole of
//! the sheet, and the check measures the instances against its outline.
//!
//! **Separation.** Parts keep `separation` mm between their material: by default the largest
//! cutting diameter among the setup's operations that machine the packed parts (a tool's
//! nominal or measured diameter, whichever is larger; a laser's spot) plus the setup's nesting
//! `gap`. A profile outside a part sweeps a band one tool diameter wide around it, so two parts
//! that far apart are each cut without touching the other, and the gap is left on top. The
//! largest tool counts because the packer knows no per-part tool. Fixtures (their footprint,
//! whatever their height), keep-outs and flaws keep the same separation from every part; a
//! part's material stays on the stock.
//!
//! **Outlines.** Each part's outline (`strategy::outline`, its silhouette seen along +Z) is grown
//! by half the separation plus the packer's margin (`pathcraft_nest::margin`) and made a polygon
//! that holds it (`pathcraft_nest::shape`): holes filled, arcs replaced by edges outside them,
//! several regions joined by thin bridges (their convex hull where no bridge fits), so other
//! parts may lie between the pieces of one part. The stock is grown by half the separation, the
//! holes by the same as the parts.
//!
//! **Turns.** A part's `nest_rotations`, or the quarter turns (`nesting::DEFAULT_TURNS`) when
//! it has none. Stored turns are exactly those values. `parts[].rotations` sets a part's
//! `nest_rotations`, `gap` the setup's nesting gap (M5.20, the UI's *Nest* editor) and
//! `keep_outs` and `flaws` its regions closed to parts (M2n.6): all count from the start
//! (separation, seed, packing) and are stored with the placements. The regions given are
//! checked as the job's are before anything is packed; a problem is `invalid_params` at the
//! region's parameter. Their number is bounded by the packer: fixtures, keep-outs and flaws
//! together are its sheet's holes, and more than `pathcraft_nest::MAX_HOLES` are `too_large`
//! before the search starts.
//!
//! **Search.** `pathcraft_nest::pack`: sparrow's placement search on jagua-rs, `budget`
//! attempts at most, seeded by `seed` or by a number derived from the nesting problem (the
//! setup, its stock, fixtures and nesting parameters, the instances' ids and parts, the parts'
//! files, transforms and turns, the separation), so nesting the same job again gives the same
//! placements and changes nothing. Placements' moves are rounded to 0.1 µm.
//!
//! **Check.** Before anything is stored, the placements are checked with the parts' true
//! outlines in `f64` (`pathcraft_nest::check`, `strategy::outline::check_holes`): every part on
//! the stock, no two parts and no part and hole closer than the separation. A layout that fails
//! is a `nest_layout` error and nothing is stored. `job.run` runs the same check on stored
//! placements (`nesting::check_stored`) and refuses parts closer than the tool's diameter, so a
//! `separation` below the largest tool's diameter is refused here.
//!
//! **Storing.** On the session's job the new `nesting` (and the turns given) is one undo step,
//! as `job.edit` makes it; a job given by `path` or inline comes back with the placements in
//! `job`, or is written to `output` as `job.save` writes a job (the CLI's `nest`). Nothing is
//! written unless the layout passed its check.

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
use crate::commands::edit::EditResult;
use crate::commands::edit::Saved;
use crate::commands::job::example_job;
use crate::edit::PatchOp;
use crate::load::JobSource;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::load::load_part;
use crate::nesting;
use crate::pipeline;
use pathcraft_geom::Vec2;
use pathcraft_job::Instance;
use pathcraft_job::MAX_INSTANCES;
use pathcraft_job::Nesting;
use pathcraft_job::Placement;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub struct Nest;

/// The attempts of the search when `budget` is not given.
pub const DEFAULT_BUDGET: u32 = 16;
/// The largest `separation` (mm).
pub const MAX_SEPARATION: f64 = 1000.0;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NestParams {
    /// Path of the job file; the nested job comes back in `job`, or is written to `output`.
    /// Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session; the placements are stored there as one undo step.
    #[serde(default)]
    pub session: bool,
    /// The job itself; the nested job comes back in `job`, or is written to `output`.
    #[serde(default)]
    pub job: Option<Value>,
    /// Where to write the nested job (with `path` or `job`; it may be the file `path` names).
    /// The result then has `written` in place of `job`. The session's job is saved with
    /// `job.save`.
    #[serde(default)]
    pub output: Option<String>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// How many instances of which parts to place (each part once, 0 to 4096 copies). Parts the
    /// list leaves out keep their number of instances, or get one if the setup's operations
    /// machine them. Default: the setup's parts as they are.
    #[serde(default)]
    pub parts: Option<Vec<NestPart>>,
    /// The seed of the search. Default: a number derived from the nesting problem, so the same
    /// job nests the same way every time.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The most attempts the search makes (1 to 1000); each places every instance once, the
    /// first that places them all is kept. Default: 16.
    #[serde(default)]
    pub budget: Option<u32>,
    /// The least distance (mm, 0 to 1000) between the material of two parts, and between a
    /// part and a fixture, keep-out or flaw. Default: the largest cutting diameter of the
    /// operations that machine the parts plus the nesting `gap`.
    #[serde(default)]
    pub separation: Option<f64>,
    /// The setup's nesting gap (mm, 0 to 1000), stored in its `nesting` with the placements
    /// (the same undo step). Default: the gap the setup has.
    #[serde(default)]
    pub gap: Option<f64>,
    /// The setup's nesting keep-outs: places on the stock no part is put in, each a `shape`
    /// (a box in the job frame, its footprint counts) and an optional `name`, as in the job
    /// file. Stored in the setup's `nesting` with the placements (the same undo step); an
    /// empty list removes them. Default: the keep-outs the setup has.
    #[serde(default)]
    pub keep_outs: Option<Vec<Region>>,
    /// The setup's nesting flaws: places of the stock (a knot, a scratch, a hole from an
    /// earlier job) no part is put on, given and stored as `keep_outs` are. Default: the flaws
    /// the setup has.
    #[serde(default)]
    pub flaws: Option<Vec<Region>>,
}

/// A place on the stock closed to parts, as the job's `nesting.keep_outs` and `nesting.flaws`
/// hold it.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Region {
    /// What it is, for the messages that name it. Default: none.
    #[serde(default)]
    pub name: String,
    /// What it covers, in the job frame (mm).
    pub shape: RegionShape,
}

/// The shape of a [`Region`].
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RegionShape {
    /// A box; its footprint seen along the placements' axis is what is closed, whatever its
    /// height.
    Box {
        /// The corner with the smaller coordinates, `[x, y, z]` (mm).
        min: [f64; 3],
        /// The corner with the larger coordinates, `[x, y, z]` (mm).
        max: [f64; 3],
    },
}

impl Region {
    fn to_job(&self) -> pathcraft_job::NestRegion {
        let RegionShape::Box { min, max } = self.shape;
        pathcraft_job::NestRegion {
            name: self.name.clone(),
            shape: pathcraft_job::FixtureShape::Box { min, max },
        }
    }
}

/// Instances of one part to place.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NestPart {
    /// A `parts[].id`.
    pub part: String,
    /// How many instances (0 to 4096). 0 puts none on the sheet: a part the setup's operations
    /// machine is then machined where it lies, and the instances are packed around it.
    pub copies: usize,
    /// The turns (degrees, 1 to 360 finite values) the part may take, stored as its
    /// `nest_rotations` with the placements (the same undo step). Default: the part's
    /// `nest_rotations`, else the quarter turns.
    #[serde(default)]
    pub rotations: Option<Vec<f64>>,
}

/// What `job.nest` did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NestView {
    pub setup: String,
    /// The separation kept (mm).
    pub separation: f64,
    /// The largest cutting diameter (mm) of the operations that machine the parts, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_diameter: Option<f64>,
    /// The setup's nesting gap (mm).
    pub gap: f64,
    pub seed: u64,
    pub budget: u32,
    /// The attempts the search made.
    pub attempts: u32,
    /// The smallest distance (mm) measured between two parts' outlines, or a part and a
    /// fixture, keep-out or flaw, within twice the separation plus 1 mm; absent when none came that
    /// close.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_gap: Option<f64>,
    /// The setup's instances with their placements, in machining order.
    pub instances: Vec<Instance>,
    /// The parts the setup's operations machine that have no instance (`copies: 0`): machined
    /// where they lie, the instances packed around them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixed: Vec<String>,
    /// The edit stored in the session (`session: true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditResult>,
    /// The nested job (`path` or `job`, without `output`), with every default written out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<Value>,
    /// The file the nested job was written to (`output`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<Saved>,
}

fn param(pointer: &str) -> Location {
    Location::Param {
        pointer: pointer.to_owned(),
    }
}

fn bad(pointer: &str, message: impl Into<String>) -> CommandError {
    CommandError::new(code::INVALID_PARAMS, message).at(param(pointer))
}

impl Command for Nest {
    const ID: &'static str = "job.nest";
    type Params = NestParams;
    type Output = NestView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Pack a setup's part instances onto its stock, apart by the tool diameter plus the gap, clear of fixtures, keep-outs and flaws, and store their placements.".into(),
            body: "Nesting places copies of the setup's parts on its box stock. The parts are \
                   those its operations machine, those with instances and those `parts` names \
                   (with their `copies`); existing instances keep their ids, new ones are \
                   `<part>-<n>`. Each part is its outline seen along +Z (a drawing's regions, a \
                   solid's silhouette; holes filled, several pieces as one rigid part). Parts \
                   keep `separation` mm apart, by default the largest cutting diameter among \
                   the operations machining them plus the setup's nesting `gap`, and keep that \
                   far from every fixture, keep-out and flaw; their material stays on the \
                   stock. A part turns only by its `nest_rotations`, or by quarter turns when it \
                   has none; `parts[].rotations` sets them, `gap` the setup's gap and \
                   `keep_outs` and `flaws` the places on the stock closed to parts (boxes in \
                   the job frame; a keep-out is a place to leave free, a flaw a defect of the \
                   stock), all stored with the placements in the same undo step. The search (sparrow on jagua-rs) is random but repeatable: `seed` \
                   (default: derived from the job) and `budget` (attempts, default 16) decide \
                   it, never the clock. The placements are checked with the true outlines \
                   before they are stored; on the session's job (`session: true`) they are one \
                   undo step, a job given by `path` or inline comes back in `job`, or is \
                   written to `output` in the job file's canonical form (`written` names the \
                   file; relative part paths are then read from its directory, with a \
                   `part_paths_relative` warning when that is another one). \
                   `copies: 0` places none of a part; one the setup machines then stays where \
                   it lies (`fixed`), the copies packed around it. G-code is made from the \
                   stored placements; `job.run` checks them again, refuses (`nest_layout`) \
                   parts that overlap or come closer than the tool's diameter and warns where \
                   they are only short of the separation. Call it after \
                   adding the parts and their operations, then `job.run`.\n\n\
                   Errors: `does_not_fit` names the instances that found no place: use a larger \
                   stock, fewer copies, more turns, a smaller separation, or a larger budget or \
                   another seed; `invalid_params` for a value out of range (a `separation` below the largest \
                   tool's diameter among them), without exactly one \
                   of `path`, `session: true` and `job`, with `output` on the session's job \
                   (save it with `job.save`), or when no operation gives a tool \
                   diameter (give `separation`); `unknown_reference` for a setup or part that \
                   is not in the job; `unsupported` for a stock that is no box, a fixture in \
                   the machine frame, or a part inside another's hole; `invalid_value` or \
                   `too_large` for an outline the packer cannot take (it names the part); \
                   `nest_layout` when the packed layout fails its check (nothing is stored; \
                   another seed); `io` or `part_changed` when a part file cannot be read or has \
                   changed, `io` also when `output` cannot be written (nothing else is \
                   changed); `no_open_job` with `session: true` and no open job; `cancelled`; \
                   `invalid_job` when the job is not valid."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    title: "No job open in the session".into(),
                    before: vec![],
                    params: json!({ "session": true }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    title: "The session's job is not written by `output`".into(),
                    before: vec![],
                    params: json!({ "session": true, "output": "nested.json" }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "A budget of no attempts".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "budget": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "A gap that is no number of millimetres".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "gap": -1 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "A keep-out that is no box".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "keep_outs": [{ "shape": { "disc": {} } }] }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "A negative separation".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "separation": -2 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    title: "Copies of a part the job does not have".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "parts": [{ "part": "lid", "copies": 4 }] }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
                Example {
                    title: "Four copies of the block, its file not at hand".into(),
                    before: vec![],
                    params: json!({ "job": example_job(), "parts": [{ "part": "block", "copies": 4 }], "seed": 7 }),
                    expect: Expect::Error(code::IO.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: NestParams) -> Result<Output<NestView>, CommandError> {
        let budget = p.budget.unwrap_or(DEFAULT_BUDGET);
        if !(1..=pathcraft_nest::MAX_ATTEMPTS).contains(&budget) {
            return Err(bad(
                "/budget",
                format!(
                    "budget {budget} is outside 1 to {} attempts",
                    pathcraft_nest::MAX_ATTEMPTS
                ),
            ));
        }
        if p.session && p.output.is_some() {
            return Err(bad(
                "/output",
                "`output` writes a job given by `path` or inline; the session's job is saved \
                 with job.save",
            ));
        }
        if let Some(s) = p.separation
            && !(s.is_finite() && (0.0..=MAX_SEPARATION).contains(&s))
        {
            return Err(bad(
                "/separation",
                format!("separation {s} mm is outside 0 to {MAX_SEPARATION}"),
            ));
        }
        if let Some(g) = p.gap
            && !(g.is_finite() && (0.0..=MAX_SEPARATION).contains(&g))
        {
            return Err(bad(
                "/gap",
                format!("gap {g} mm is outside 0 to {MAX_SEPARATION}"),
            ));
        }
        if let Some(list) = &p.parts {
            if list.is_empty() {
                return Err(bad(
                    "/parts",
                    "`parts` names no part; leave it out to nest the setup's parts",
                ));
            }
            let mut seen = BTreeSet::new();
            for (i, e) in list.iter().enumerate() {
                if e.copies > MAX_INSTANCES {
                    return Err(bad(
                        &format!("/parts/{i}/copies"),
                        format!("{} copies; give 0 to {MAX_INSTANCES}", e.copies),
                    ));
                }
                if !seen.insert(e.part.as_str()) {
                    return Err(bad(
                        &format!("/parts/{i}/part"),
                        format!("part `{}` is named twice", e.part),
                    ));
                }
                if let Some(turns) = &e.rotations {
                    let max = pathcraft_nest::MAX_ROTATIONS;
                    if !(1..=max).contains(&turns.len()) {
                        return Err(bad(
                            &format!("/parts/{i}/rotations"),
                            format!("{} turns; give 1 to {max}", turns.len()),
                        ));
                    }
                    if let Some(k) = turns.iter().position(|t| !t.is_finite()) {
                        return Err(bad(
                            &format!("/parts/{i}/rotations/{k}"),
                            "a turn must be a finite number of degrees",
                        ));
                    }
                }
            }
        }
        let mut loaded = load_job(
            ctx,
            &JobSource {
                path: p.path.clone(),
                job: p.job.clone(),
                session: p.session,
            },
        )?;
        let si = pipeline::setup_index(&loaded, p.setup.as_deref())?;
        // The parts whose turns the call sets, by index, with the turns.
        let mut new_turns: Vec<(usize, Vec<f64>)> = Vec::new();
        if let Some(list) = &p.parts {
            for (i, e) in list.iter().enumerate() {
                let Some(pi) = loaded.job.parts.iter().position(|q| q.id == e.part) else {
                    return Err(CommandError::new(
                        code::UNKNOWN_REFERENCE,
                        format!("no part `{}` in the job", e.part),
                    )
                    .at(param(&format!("/parts/{i}/part"))));
                };
                if let Some(t) = &e.rotations {
                    new_turns.push((pi, t.clone()));
                }
            }
        }
        // The gap and the turns given are the job's from here on: the separation, the default
        // seed, the packing and what is stored all read them.
        for (pi, turns) in &new_turns {
            if let Some(part) = loaded.job.parts.get_mut(*pi) {
                part.nest_rotations = Some(turns.clone());
            }
        }
        if let Some(g) = p.gap
            && let Some(s) = loaded.job.setups.get_mut(si)
        {
            s.nesting.get_or_insert_with(Nesting::default).gap = g;
        }
        let regions_given = p.keep_outs.is_some() || p.flaws.is_some();
        if let Some(s) = loaded.job.setups.get_mut(si) {
            if let Some(k) = &p.keep_outs {
                s.nesting.get_or_insert_with(Nesting::default).keep_outs =
                    k.iter().map(Region::to_job).collect();
            }
            if let Some(f) = &p.flaws {
                s.nesting.get_or_insert_with(Nesting::default).flaws =
                    f.iter().map(Region::to_job).collect();
            }
        }
        if regions_given {
            // The regions are the job's from here on, so they are checked as the job's are
            // before anything is packed around them; a problem points at the parameter.
            let v = serde_json::to_value(&loaded.job)
                .map_err(|e| CommandError::new(code::INVALID_JOB, format!("the job: {e}")))?;
            crate::commands::edit::validate(ctx, &v, "/keep_outs").map_err(|mut e| {
                let prefix = format!("/setups/{si}/nesting");
                let to_param = |l: &mut Option<Location>| {
                    if let Some(Location::Job { pointer, .. }) = l
                        && let Some(rest) = pointer.strip_prefix(&prefix)
                        && (rest.starts_with("/keep_outs") || rest.starts_with("/flaws"))
                    {
                        *l = Some(param(rest));
                    }
                };
                to_param(&mut e.location);
                for d in &mut e.diagnostics {
                    to_param(&mut d.location);
                }
                e.code = code::INVALID_PARAMS.into();
                e.message = match e.diagnostics.first() {
                    Some(d) => format!("the keep-outs and flaws are not valid: {}", d.message),
                    None => e.message,
                };
                e
            })?;
        }
        let loaded = loaded;
        let job = &loaded.job;
        let s = job
            .setups
            .get(si)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
        let Some(sheet) = nesting::sheet(s) else {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                "instances are placed on a stock of a given size; give the stock as a `box`",
            )
            .at(loaded.locate(&format!("/setups/{si}/stock/shape"))));
        };
        let fail = |e: pathcraft_strategy::StrategyError| pipeline::strategy_error(&loaded, e);
        let holes = nesting::sheet_holes(s, si).map_err(fail)?;

        let instances = plan(job, si, p.parts.as_deref())?;
        if instances.is_empty() {
            return Err(bad(
                "/parts",
                "nothing to nest: no operation of the setup machines a part, no part has \
                 instances and `parts` names none",
            ));
        }
        let ids: BTreeSet<String> = instances.iter().map(|i| i.part.clone()).collect();
        // Parts the setup machines that get no instance stay where they lie, and the instances
        // are packed around them.
        let fixed = nesting::fixed_parts(job, s, &instances);
        let mut all_ids = ids.clone();
        all_ids.extend(fixed.iter().map(|f| f.part.clone()));
        let gap = s.nesting.as_ref().map_or(0.0, |n| n.gap);
        let tool = nesting::tool_diameter(job, s, &all_ids);
        let mut diagnostics = Vec::new();
        let separation = match (p.separation, tool) {
            (Some(sep), Some(d)) if sep < d - pathcraft_nest::check::SLACK => {
                return Err(bad(
                    "/separation",
                    format!(
                        "the separation of {sep} mm is less than the largest tool's {d} mm: a \
                         profile around one part would cut into its neighbour, and job.run \
                         refuses such a layout; give at least {d} mm"
                    ),
                ));
            }
            (Some(sep), tool) => {
                let need = tool.unwrap_or(0.0) + gap;
                if sep < need {
                    diagnostics.push(Diagnostic::new(
                        Severity::Warning,
                        code::NEST_LAYOUT,
                        format!(
                            "the separation of {sep} mm is less than the largest tool's {} mm \
                             plus the gap of {gap} mm: job.run warns where parts come closer \
                             than that",
                            tool.unwrap_or(0.0)
                        ),
                        Some(param("/separation")),
                    ));
                }
                sep
            }
            (None, Some(d)) => d + gap,
            (None, None) => {
                return Err(bad(
                    "/separation",
                    "no operation of the setup machines the parts to nest, so no tool \
                     diameter gives their separation; give `separation`",
                ));
            }
        };
        if !(separation.is_finite() && separation <= MAX_SEPARATION) {
            return Err(bad(
                "/separation",
                format!("the separation of {separation} mm is above {MAX_SEPARATION}"),
            ));
        }
        let why = match (p.separation, tool) {
            (Some(_), _) => "as given".to_owned(),
            (None, Some(d)) => format!("the largest tool's {d} mm plus the gap of {gap} mm"),
            (None, None) => String::new(),
        };

        // The parts, their true outlines and their packer's polygons.
        let mut geoms: BTreeMap<String, (usize, PartGeom)> = BTreeMap::new();
        for id in &all_ids {
            ctx.checkpoint()?;
            let Some((pi, part)) = job.parts.iter().enumerate().find(|(_, q)| &q.id == id) else {
                continue;
            };
            let (geom, d) = load_part(ctx, &loaded, pi, part, true)?;
            diagnostics.extend(d);
            geoms.insert(id.clone(), (pi, geom));
        }
        let diameter = geoms
            .iter()
            .filter(|(id, _)| ids.contains(*id))
            .map(|(_, (_, g))| {
                let b = g.bbox();
                let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
                (w * w + h * h).sqrt()
            })
            .fold(0.0, f64::max)
            + separation;
        let half_sep = separation / 2.0;
        let area = sheet.grown(half_sep);
        let half_diagonal = 0.5 * (area.max - area.min).length();
        let margin = pathcraft_nest::margin(half_diagonal, diameter);
        let mut outlines = BTreeMap::new();
        let mut shapes = BTreeMap::new();
        for (id, (pi, geom)) in &geoms {
            let at = format!("/parts/{pi}");
            let raw = nesting::outline_of(geom, 0.0, &ctx.cancel, &at).map_err(fail)?;
            if !ids.contains(id) {
                outlines.insert(id.clone(), raw);
                continue;
            }
            let grown =
                nesting::outline_of(geom, half_sep + margin, &ctx.cancel, &at).map_err(fail)?;
            let shape = pathcraft_nest::shape::shape(&grown.regions, *pi)
                .map_err(|e| fail(nesting::nest_error(e, &at, |k| Some(format!("/parts/{k}")))))?;
            outlines.insert(id.clone(), raw);
            shapes.insert(id.clone(), shape);
        }

        let mut items = Vec::with_capacity(instances.len());
        for inst in &instances {
            let (Some(shape), Some(part)) = (shapes.get(&inst.part), job.part(&inst.part)) else {
                return Err(CommandError::new(
                    code::INVALID_JOB,
                    format!("instance `{}`: no part `{}`", inst.id, inst.part),
                ));
            };
            items.push(Item {
                points: shape.points.clone(),
                turns: nesting::turns(part),
            });
        }
        let pack_sheet = PackSheet {
            area,
            holes: holes
                .iter()
                .map(|h| h.rect)
                .chain(fixed.iter().filter_map(|f| {
                    let b = geoms.get(&f.part)?.1.bbox();
                    Some(pathcraft_nest::Rect {
                        min: Vec2::new(b.min.x, b.min.y),
                        max: Vec2::new(b.max.x, b.max.y),
                    })
                }))
                .map(|r| r.grown(half_sep + margin))
                .collect(),
        };
        let seed = p
            .seed
            .unwrap_or_else(|| derived_seed(job, si, &instances, separation));
        let (placements, attempts) = pack(
            ctx,
            &loaded,
            si,
            &instances,
            &items,
            &pack_sheet,
            seed,
            budget,
        )?;

        let mut placed = instances;
        for (inst, pl) in placed.iter_mut().zip(&placements) {
            inst.placement = Placement {
                offset: [round(pl.offset.x), round(pl.offset.y), 0.0],
                rotation_deg: pl.angle_deg,
                ..Placement::default()
            };
        }

        // The check of what is stored, with the true outlines in f64: every problem refuses.
        let cutting = nesting::cutting(job, s);
        let rules = nesting::Rules {
            separation,
            why: &why,
            cutting: &cutting,
            all_refuse: true,
        };
        let layout = nesting::check_layout(
            si,
            &placed,
            &fixed,
            &outlines,
            sheet,
            &holes,
            &rules,
            &ctx.cancel,
        )
        .map_err(fail)?;
        let min_gap = layout.min_gap;
        if let Some(first) = layout.problems.first() {
            let mut e = CommandError::new(
                code::NEST_LAYOUT,
                format!(
                    "the packed layout failed its check, so nothing was stored (another seed \
                     may pass): {}",
                    first.message
                ),
            );
            e.diagnostics = layout
                .problems
                .iter()
                .map(|q| q.message.clone())
                .chain(layout.more_note())
                .map(|m| Diagnostic::new(Severity::Error, code::NEST_LAYOUT, m, None))
                .collect();
            return Err(e);
        }

        let mut nesting_value: Nesting = s.nesting.clone().unwrap_or_default();
        nesting_value.instances = placed.clone();
        let value = serde_json::to_value(&nesting_value)
            .map_err(|e| CommandError::new(code::INVALID_JOB, format!("the nesting: {e}")))?;
        let pointer = format!("/setups/{si}/nesting");
        ctx.checkpoint()?;
        let summary = format!(
            "nest {} instances on setup `{}` (seed {seed})",
            placed.len(),
            s.id
        );
        let setup_id = s.id.clone();
        let (edit, job_out, written) = if loaded.session {
            let mut ops = vec![PatchOp::Add {
                path: pointer,
                value,
            }];
            for (pi, turns) in &new_turns {
                ops.push(PatchOp::Add {
                    path: format!("/parts/{pi}/nest_rotations"),
                    value: json!(turns),
                });
            }
            let new = crate::commands::edit::apply_and_validate(ctx, &ops, "/setup")?;
            let out = crate::commands::edit::commit(ctx, new, Self::ID, summary, None)?;
            diagnostics.extend(out.diagnostics);
            (Some(out.value), None, None)
        } else {
            let mut v = serde_json::to_value(&loaded.job)
                .map_err(|e| CommandError::new(code::INVALID_JOB, format!("the job: {e}")))?;
            match v.pointer_mut(&format!("/setups/{si}")) {
                Some(Value::Object(o)) => {
                    o.insert("nesting".into(), value);
                }
                _ => return Err(CommandError::new(code::INVALID_JOB, "no setup")),
            }
            let new = crate::commands::edit::validate(ctx, &v, "/job")?;
            match &p.output {
                Some(path) => {
                    diagnostics.extend(crate::commands::edit::part_path_warnings(
                        &new,
                        p.path.as_deref(),
                        path,
                    ));
                    let text = new.to_json();
                    ctx.host.write(path, text.as_bytes()).map_err(|e| {
                        CommandError::new(code::IO, format!("cannot write {path}: {e}")).at(
                            Location::File {
                                path: path.clone(),
                                pointer: None,
                                line: None,
                                column: None,
                            },
                        )
                    })?;
                    let saved = Saved {
                        path: path.clone(),
                        bytes: text.len(),
                        sha256: crate::sha256::hex(text.as_bytes()),
                    };
                    (None, None, Some(saved))
                }
                None => {
                    let out = serde_json::to_value(&new).map_err(|e| {
                        CommandError::new(code::INVALID_JOB, format!("the job: {e}"))
                    })?;
                    (None, Some(out), None)
                }
            }
        };
        Ok(Output {
            value: NestView {
                setup: setup_id,
                separation,
                tool_diameter: tool,
                gap,
                seed,
                budget,
                attempts,
                min_gap,
                instances: placed,
                fixed: fixed.iter().map(|f| f.part.clone()).collect(),
                edit,
                job: job_out,
                written,
            },
            diagnostics,
        })
    }
}

/// `x` rounded to 0.1 µm.
fn round(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}

/// One instance's polygon and turns.
#[cfg_attr(not(feature = "nest"), allow(dead_code))]
struct Item {
    points: Vec<Vec2>,
    turns: Vec<f64>,
}

/// The sheet as the packer takes it.
#[cfg_attr(not(feature = "nest"), allow(dead_code))]
struct PackSheet {
    area: pathcraft_nest::Rect,
    holes: Vec<pathcraft_nest::Rect>,
}

/// The instances setup `si` will hold (module docs, "What is packed"), unplaced.
fn plan(
    job: &pathcraft_job::Job,
    si: usize,
    parts: Option<&[NestPart]>,
) -> Result<Vec<Instance>, CommandError> {
    let Some(s) = job.setups.get(si) else {
        return Ok(Vec::new());
    };
    let existing: Vec<&Instance> = s.nesting.iter().flat_map(|n| &n.instances).collect();
    let machined = nesting::machined(job, s);
    let listed: BTreeMap<&str, usize> = parts
        .unwrap_or_default()
        .iter()
        .map(|e| (e.part.as_str(), e.copies))
        .collect();
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for part in &job.parts {
        let id = part.id.as_str();
        let have = existing.iter().filter(|i| i.part == id).count();
        let n = match listed.get(id) {
            Some(&c) => c,
            None if have > 0 => have,
            None if machined.contains(id) => 1,
            None => 0,
        };
        if n > 0 {
            count.insert(id, n);
        }
    }
    let total: usize = count.values().sum();
    if total > MAX_INSTANCES {
        return Err(CommandError::new(
            code::TOO_LARGE,
            format!("{total} instances; a setup holds at most {MAX_INSTANCES}"),
        )
        .at(param("/parts")));
    }
    let mut used: BTreeSet<String> = job
        .setups
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != si)
        .flat_map(|(_, s)| s.nesting.iter().flat_map(|n| &n.instances))
        .map(|i| i.id.clone())
        .collect();
    let mut out = Vec::with_capacity(total);
    let mut kept: BTreeMap<&str, usize> = BTreeMap::new();
    for inst in &existing {
        let want = count.get(inst.part.as_str()).copied().unwrap_or(0);
        let k = kept.entry(inst.part.as_str()).or_default();
        if *k < want && !used.contains(&inst.id) {
            *k += 1;
            used.insert(inst.id.clone());
            out.push(Instance {
                id: inst.id.clone(),
                part: inst.part.clone(),
                placement: Placement::default(),
            });
        }
    }
    for part in &job.parts {
        let id = part.id.as_str();
        let want = count.get(id).copied().unwrap_or(0);
        let have = kept.get(id).copied().unwrap_or(0);
        let mut n = 1usize;
        for _ in have..want {
            while used.contains(&format!("{id}-{n}")) {
                n += 1;
            }
            let new = format!("{id}-{n}");
            used.insert(new.clone());
            out.push(Instance {
                id: new,
                part: id.to_owned(),
                placement: Placement::default(),
            });
        }
    }
    Ok(out)
}

/// The default seed: the first 8 bytes of the SHA-256 of the nesting problem (module docs).
fn derived_seed(
    job: &pathcraft_job::Job,
    si: usize,
    instances: &[Instance],
    separation: f64,
) -> u64 {
    let s = job.setups.get(si);
    // A setup without `nesting` reads as the defaults, so nesting it again keeps the seed.
    let n = s.and_then(|s| s.nesting.clone()).unwrap_or_default();
    let problem = json!({
        "nest": "pathcraft.nest/1",
        "setup": s.map(|s| &s.id),
        "stock": s.map(|s| &s.stock),
        "fixtures": s.map(|s| &s.fixtures),
        "gap": n.gap,
        "keep_outs": n.keep_outs,
        "flaws": n.flaws,
        "instances": instances.iter().map(|i| [&i.id, &i.part]).collect::<Vec<_>>(),
        "parts": job.parts.iter().map(|p| json!({
            "id": p.id, "sha256": p.source.sha256, "transform": p.transform,
            "units": p.units_in_file, "turns": p.nest_rotations,
        })).collect::<Vec<_>>(),
        "separation": separation,
    });
    let d = crate::sha256::digest(problem.to_string().as_bytes());
    let mut b = [0u8; 8];
    for (o, i) in b.iter_mut().zip(d) {
        *o = i;
    }
    u64::from_be_bytes(b)
}

/// Runs the packer; its failures become located errors.
#[cfg(feature = "nest")]
#[allow(clippy::too_many_arguments)]
fn pack(
    ctx: &Ctx,
    loaded: &Loaded,
    si: usize,
    instances: &[Instance],
    items: &[Item],
    sheet: &PackSheet,
    seed: u64,
    budget: u32,
) -> Result<(Vec<pathcraft_nest::Placement>, u32), CommandError> {
    use pathcraft_nest::pack::PackError;
    let pack_items: Vec<pathcraft_nest::pack::PackItem> = items
        .iter()
        .map(|i| pathcraft_nest::pack::PackItem {
            points: i.points.clone(),
            rotations_deg: i.turns.clone(),
        })
        .collect();
    let s = pathcraft_nest::pack::Sheet {
        area: sheet.area,
        holes: sheet.holes.clone(),
    };
    let part_at = |k: usize| {
        instances
            .get(k)
            .and_then(|i| loaded.job.parts.iter().position(|p| p.id == i.part))
            .map(|pi| format!("/parts/{pi}"))
    };
    let stock_at = format!("/setups/{si}/stock");
    match pathcraft_nest::pack::pack(
        &pack_items,
        &s,
        pathcraft_nest::pack::Budget {
            seed,
            attempts: budget,
        },
        &ctx.cancel,
    ) {
        Ok(p) => Ok((p.placements, p.attempts)),
        Err(PackError::Nest(pathcraft_nest::NestError::Cancelled)) => Err(crate::cancelled()),
        Err(PackError::Nest(e)) => Err(pipeline::strategy_error(
            loaded,
            nesting::nest_error(e, &stock_at, part_at),
        )),
        Err(PackError::DoesNotFit {
            larger,
            unplaced,
            attempts,
        }) => {
            let name = |k: &usize| {
                instances
                    .get(*k)
                    .map(|i| format!("`{}` (part `{}`)", i.id, i.part))
                    .unwrap_or_default()
            };
            let (list, why) = if larger.is_empty() {
                (
                    &unplaced,
                    format!(
                        "found no place on the stock in {attempts} attempts (seed {seed}); a \
                         larger stock, fewer copies, more turns (`nest_rotations`), a smaller \
                         separation, a larger `budget` or another seed may help"
                    ),
                )
            } else {
                (
                    &larger,
                    "are larger than the stock in every turn they may take, with the \
                     separation around them"
                        .to_owned(),
                )
            };
            let names: Vec<String> = list.iter().map(name).collect();
            let mut e = CommandError::new(
                code::DOES_NOT_FIT,
                format!(
                    "{} {} {why}; nothing was stored",
                    if names.len() == 1 {
                        "instance"
                    } else {
                        "instances"
                    },
                    names.join(", ")
                ),
            )
            .at(loaded.locate(&stock_at));
            e.diagnostics = list
                .iter()
                .map(|k| {
                    Diagnostic::new(
                        Severity::Error,
                        code::DOES_NOT_FIT,
                        format!("instance {} does not fit on the stock", name(k)),
                        part_at(*k).map(|p| loaded.locate(&p)),
                    )
                })
                .collect();
            Err(e)
        }
    }
}

/// Without the `nest` feature there is no packer.
#[cfg(not(feature = "nest"))]
#[allow(clippy::too_many_arguments)]
fn pack(
    _ctx: &Ctx,
    _loaded: &Loaded,
    _si: usize,
    _instances: &[Instance],
    _items: &[Item],
    _sheet: &PackSheet,
    _seed: u64,
    _budget: u32,
) -> Result<(Vec<pathcraft_nest::Placement>, u32), CommandError> {
    Err(CommandError::new(
        code::UNSUPPORTED,
        "this build has no nesting (pathcraft-engine's `nest` feature)",
    ))
}

#[cfg(test)]
#[path = "nest_tests.rs"]
mod tests;
