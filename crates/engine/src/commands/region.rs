//! `op.region`: the area an operation would cut, seen along its tool axis, for the 3D view to
//! shade while the operation's geometry is chosen (M2d.2). It plans nothing and changes
//! nothing: the operation, as given, is put into the job in place of the one with its id (or
//! after the setup's operations), the job is validated as a whole, and the strategy crate's own
//! region building (`strategy::area`) gives the area.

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
use crate::commands::job::example_job;
use crate::load::JobSource;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::load::load_part;
use crate::pipeline;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_job::OpKind;
use pathcraft_job::ProfileSide;
use pathcraft_job::StockShape;
use pathcraft_job::WcsOrigin;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

pub struct Region;

/// The default chord tolerance of arcs, mm: the 3D view's (`view.scene`).
pub const DEFAULT_TOLERANCE: f64 = crate::commands::view::DEFAULT_TOLERANCE;
/// Most points of all the area's boundaries together; a larger area is `too_large`.
pub const MAX_POINTS: usize = 200_000;
/// Most holes listed for drilling.
pub const MAX_HOLES: usize = 100_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegionParams {
    /// Path of the job file. Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session, with its unsaved edits.
    #[serde(default)]
    pub session: bool,
    /// The job itself.
    #[serde(default)]
    pub job: Option<Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// The operation as in the job file, as it would be: an operation of the setup with the
    /// same `id` is replaced by it, otherwise it is added after the setup's operations (without
    /// an `id` it is named by its kind, as `op.add` names it). Nothing is changed in the job.
    pub op: Value,
    /// The id of the operation of the setup a new operation goes before, where its place
    /// matters: a pocket that clears a V-carving's floor (`pocket.clears`) comes before its
    /// carving. Default: after the setup's operations. Only for an operation the setup does
    /// not have yet.
    #[serde(default)]
    pub before: Option<String>,
    /// Tools to add to the job's tools for this call, as in the job file (`{ "id", "tool" }`):
    /// a tool the operation names that the job does not have yet (one of the user's library).
    #[serde(default)]
    pub tools: Vec<Value>,
    /// Chord tolerance for arcs, mm (0.0001 to 10). Default 0.01, the 3D view's.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Most points of the area's boundaries together (1 to 200 000); a larger area is an
    /// error, never cut short. Default 200 000.
    #[serde(default)]
    pub max_points: Option<usize>,
}

/// A closed area with holes: the outer boundary counter-clockwise, each hole clockwise (seen
/// along the tool axis), as points (x, y) of the workpiece frame, arcs as chords, the first
/// point not repeated at the end.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AreaView {
    pub outer: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
}

/// A hole drilling makes: a selected circle of the drawing.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HoleView {
    /// The curve's index (`geometry.select.curves`).
    pub curve: usize,
    /// Its centre (x, y) in the workpiece frame.
    pub at: [f64; 2],
    /// The circle's diameter in the drawing, mm (the tool cuts `tool_diameter`).
    pub diameter: f64,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RegionView {
    pub setup: String,
    /// The operation's id.
    pub op: String,
    /// `pocket`, `adaptive`, `profile` or `drill`.
    pub kind: String,
    /// A profile's side: `outside`, `inside` or `on`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<ProfileSide>,
    /// The tool axis the area is seen along, in the workpiece frame: +Z, or with `wrapped` the
    /// tool axis over the drawing's line `s = 0`, which is +Z too.
    pub axis: [f64; 3],
    /// The height of the area along the axis, mm: the operation's bottom with `allowance_z`,
    /// or its top when it has no bottom yet. With `wrapped` it is radial, from the wrap
    /// cylinder (negative below its surface).
    pub z: f64,
    /// A wrapped operation (`tool_axis.wrapped`): the cylinder its drawing lies on. `areas` and
    /// `holes` are then on the unrolled plane, `(x, s)`: along the joint's axis and arc length
    /// at the wrap radius, which this cylinder's map lays on the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapped: Option<crate::commands::view::WrapView>,
    /// The diameter the tool cuts, mm.
    pub tool_diameter: f64,
    /// What the tool sweeps: a pocket's or adaptive clearing's cleared area (its regions less
    /// the corners the round tool cannot reach, islands left standing), a profile's band as wide as the tool on its
    /// side (`on`: on both sides of the curves). Empty for drilling.
    pub areas: Vec<AreaView>,
    /// Drilling: each circle drilled; the tool cuts a disc of `tool_diameter` there.
    pub holes: Vec<HoleView>,
    /// Points in `areas`, at most `max_points`.
    pub points: usize,
    /// The chord tolerance used, mm.
    pub tolerance: f64,
}

fn param(pointer: &str) -> Location {
    Location::Param {
        pointer: pointer.to_owned(),
    }
}

/// The ids of the parts the setup's frame and the operation need: the operation's part (the
/// job's only part when it names none), a stock built from a part, a WCS on a part's point.
fn needed_parts(job: &pathcraft_job::Job, setup: usize, op: usize) -> Vec<String> {
    let mut ids = Vec::new();
    let Some(s) = job.setups.get(setup) else {
        return ids;
    };
    let part = s
        .operations
        .get(op)
        .and_then(|o| job.operation_part(o))
        .map(str::to_owned);
    ids.extend(part);
    if let StockShape::FromPart { part, .. } = &s.stock.shape {
        ids.push(part.clone());
    }
    if let WcsOrigin::PartPoint { part, .. } = &s.wcs.origin {
        ids.push(part.clone());
    }
    ids
}

/// A boundary as chords within `tol`, counting against `budget` of `limit` points.
fn points(
    p: &Polyline,
    tol: f64,
    budget: &mut usize,
    limit: usize,
) -> Result<Vec<[f64; 2]>, CommandError> {
    let too_large = || {
        CommandError::new(
            code::TOO_LARGE,
            format!(
                "the area has more than {limit} points at the tolerance {tol} mm: a coarser \
                 tolerance or a higher max_points shows it"
            ),
        )
        .at(param("/max_points"))
    };
    let pts = p.linearize(tol, *budget).map_err(|_| too_large())?;
    *budget = budget.checked_sub(pts.len()).ok_or_else(too_large)?;
    Ok(pts.iter().map(|q| [q.x, q.y]).collect())
}

impl Command for Region {
    const ID: &'static str = "op.region";
    type Params = RegionParams;
    type Output = RegionView;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "The area an operation would cut, seen along its tool axis: a pocket's cleared area, a profile's band on its side, drilling's holes, thread milling's rings.".into(),
            body: "For a profile, a pocket, adaptive clearing, drilling or thread milling on a 2D drawing, without planning or \
                   changing anything: the operation is given as it would be (an operation of \
                   the setup with its `id` is replaced by it for this call, otherwise it is \
                   added, after the setup's operations or before the one `before` names), the job is validated as a whole, and the area comes from the \
                   strategies' own regions, in the setup's workpiece frame. A pocket (and \
                   adaptive clearing, which keeps its passes in the pocket's zone) clears its \
                   regions (islands left standing) less the corners the round tool cannot \
                   reach; a profile sweeps a band as wide as the tool outside or inside its \
                   regions (allowance_xy away from them), or on both sides of its curves; \
                   drilling cuts the tool's disc at each selected circle; thread milling cuts \
                   the ring from each selected circle out to the thread's major diameter (a \
                   hole) or in to its minor diameter (a boss), and gives the error its \
                   calculation would for a thread it cannot cut. What the operation \
                   cannot cut (a region narrower than the tool, a curve that is not a circle) is \
                   a warning; what it cannot work on (an open curve in a pocket, crossing \
                   curves) is the error its calculation would give. Problems are located in the \
                   job with the operation in place. A wrapped profile, pocket or drilling \
                   (`tool_axis.wrapped`) gives its area on the unrolled plane, `(x, s)`: along \
                   the rotary joint's axis and arc length at the wrap radius, with `wrapped`, \
                   the cylinder that lays it on the part and the area's rings laid on it as \
                   chords (`lines_f32`). Any other tool axis than +Z is \
                   `unsupported_axis_mode`. The 3D view shades it while the operation's \
                   geometry is chosen. Call it to check what an operation will cut before \
                   adding it, or after changing its geometry selection.\n\n\
                   Errors: `no_open_job` with `session: true` and no open job; `invalid_job` \
                   when the job with the operation is invalid (an unknown tool, a 3D part where \
                   a drawing is needed): fix the fields the diagnostics point at; `unsupported` \
                   for an operation kind without an area of its own (facing, the 3D \
                   strategies); `invalid_params` for a parameter out of range (`tolerance`), or a `before` that \
                   names no operation of the setup or comes with an operation the setup has."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "No job open in the session".into(),
                    params: json!({ "session": true, "op": { "id": "pocket" } }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    before: vec![],
                    title: "Facing has no area of its own to show".into(),
                    params: json!({ "job": example_job(), "op": {
                        "id": "op-1", "tool": "flat6", "kind": { "facing": {} },
                        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
                    } }),
                    expect: Expect::Error(code::UNSUPPORTED.into()),
                },
                Example {
                    before: vec![],
                    title: "A pocket with a tool the job does not have".into(),
                    params: json!({ "job": example_job(), "op": {
                        "tool": "nope", "kind": { "pocket": {} },
                        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                        "heights": { "bottom": -3 }
                    } }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example {
                    before: vec![],
                    title: "A tolerance out of range".into(),
                    params: json!({ "session": true, "op": {}, "tolerance": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    before: vec![],
                    title: "A pocket on a 3D part: profile, pocket and drilling read a drawing".into(),
                    params: json!({ "job": example_job(), "op": {
                        "tool": "flat6", "kind": { "pocket": {} },
                        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                        "heights": { "bottom": -3 }
                    } }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: RegionParams) -> Result<Output<RegionView>, CommandError> {
        let tol = p.tolerance.unwrap_or(DEFAULT_TOLERANCE);
        if !(1e-4..=10.0).contains(&tol) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("tolerance {tol} mm is outside 0.0001 to 10"),
            )
            .at(param("/tolerance")));
        }
        let limit = p.max_points.unwrap_or(MAX_POINTS);
        if !(1..=MAX_POINTS).contains(&limit) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("max_points {limit} is outside 1 to {MAX_POINTS}"),
            )
            .at(param("/max_points")));
        }
        let Value::Object(mut op) = p.op else {
            return Err(
                CommandError::new(code::INVALID_PARAMS, "`op` must be an object").at(param("/op")),
            );
        };
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let si = pipeline::setup_index(&loaded, p.setup.as_deref())?;
        let mut job = serde_json::to_value(&loaded.job).unwrap_or(Value::Null);
        let ops = job
            .pointer(&format!("/setups/{si}/operations"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let id = match op.get("id") {
            Some(Value::String(id)) => id.clone(),
            Some(_) => {
                return Err(
                    CommandError::new(code::INVALID_PARAMS, "`id` must be a string")
                        .at(param("/op/id")),
                );
            }
            None => {
                let id = super::edit::free_op_id(
                    |id| {
                        loaded
                            .job
                            .setups
                            .iter()
                            .any(|s| s.operations.iter().any(|o| o.id == id))
                    },
                    &op.get("kind").cloned().unwrap_or_default(),
                );
                op.insert("id".into(), Value::String(id.clone()));
                id
            }
        };
        let oi = ops
            .iter()
            .position(|o| o["id"].as_str() == Some(id.as_str()))
            .unwrap_or(ops.len());
        let mut ops = ops;
        // A new operation's place (`before`); an operation the setup has keeps its own.
        let oi = match &p.before {
            None => oi,
            Some(_) if oi < ops.len() => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    format!(
                        "`before` places a new operation, and the setup has `{id}` already: \
                         leave it out"
                    ),
                )
                .at(param("/before")));
            }
            Some(b) => ops
                .iter()
                .position(|o| o["id"].as_str() == Some(b.as_str()))
                .ok_or_else(|| {
                    CommandError::new(
                        code::INVALID_PARAMS,
                        format!("no operation `{b}` in the setup to go before"),
                    )
                    .at(param("/before"))
                })?,
        };
        match ops.get_mut(oi) {
            Some(slot) if p.before.is_none() => *slot = Value::Object(op),
            // `oi` is a position in `ops`.
            Some(_) => ops.insert(oi, Value::Object(op)),
            None => ops.push(Value::Object(op)),
        }
        if let Some(slot) = job.pointer_mut(&format!("/setups/{si}/operations")) {
            *slot = Value::Array(ops);
        }
        if !p.tools.is_empty()
            && let Some(tools) = job.get_mut("tools").and_then(Value::as_array_mut)
        {
            tools.extend(p.tools);
        }
        let candidate = Loaded {
            job: crate::commands::edit::validate(ctx, &job, "/op")?,
            path: loaded.path,
            session: loaded.session,
            inlays: None,
        };
        // A clearing pocket shows the area it clears for its carving (D79, `crate::inlay`).
        let candidate = crate::inlay::resolve(ctx, &candidate)?.unwrap_or(candidate);
        let job = &candidate.job;
        let o = job
            .setups
            .get(si)
            .and_then(|s| s.operations.get(oi))
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no operation"))?;
        let side = match &o.kind {
            OpKind::Profile(pr) => Some(pr.side),
            _ => None,
        };
        let kind = o.kind.clone();
        if !matches!(
            kind,
            OpKind::Pocket(_)
                | OpKind::Adaptive(_)
                | OpKind::Profile(_)
                | OpKind::Drill(_)
                | OpKind::Thread(_)
        ) {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "the cut area is shown for profile, pocket, adaptive clearing, drilling and \
                     thread milling, not for {}",
                    kind.name()
                ),
            )
            .at(candidate.locate(&format!("/setups/{si}/operations/{oi}/kind"))));
        }

        // Only the parts this needs: an imported 3D part elsewhere in the job costs nothing.
        let mut diagnostics = Vec::new();
        let mut parts: BTreeMap<String, PartGeom> = BTreeMap::new();
        for want in needed_parts(job, si, oi) {
            if parts.contains_key(&want) {
                continue;
            }
            if let Some((i, part)) = job.parts.iter().enumerate().find(|(_, x)| x.id == want) {
                let (geom, d) = load_part(ctx, &candidate, i, part, false)?;
                diagnostics.extend(d);
                parts.insert(want, geom);
            }
        }
        // The area of every instance the setup places (`crate::nesting`).
        let parts =
            crate::nesting::placed_parts(&candidate, si, parts, crate::nesting::Stock::Any)?;
        let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
        let fail = |e: pathcraft_strategy::StrategyError| pipeline::strategy_error(&candidate, e);
        // A wrapped operation's area is the one its strategy clears on the unrolled plane
        // (`strategy::wrap`), resolved on the machine's rotary joint; never the drawing read
        // along +Z (rule 7).
        let (mut c, wrap) = match &o.tool_axis {
            pathcraft_job::ToolAxis::Wrapped { .. } => {
                let axis_at =
                    candidate.locate(&format!("/setups/{si}/operations/{oi}/tool_axis/wrapped"));
                if !matches!(
                    kind,
                    OpKind::Pocket(_) | OpKind::Profile(_) | OpKind::Drill(_)
                ) {
                    return Err(CommandError::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        format!(
                            "`{}` is not wrapped onto a cylinder; profile, pocket and drill are",
                            kind.name()
                        ),
                    )
                    .at(axis_at));
                }
                let Some(machine) = job.resolve_machine(&ctx.machines) else {
                    return Err(CommandError::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        "a wrapped operation is resolved on the machine's rotary joint, and the \
                         job names no machine of the library",
                    )
                    .at(axis_at));
                };
                let (c, w) =
                    pathcraft_strategy::wrap::unrolled_context(job, machine, si, oi, &bbox)
                        .map_err(fail)?;
                (c, Some(w))
            }
            _ => (
                pathcraft_strategy::Context::from_job(job, si, oi, &bbox).map_err(fail)?,
                None,
            ),
        };
        c.feed_cap = pipeline::feed_cap(job.resolve_machine(&ctx.machines), o);
        let part = job.operation_part(o).map(str::to_owned);
        if let Some(geom) = part.as_deref().and_then(|id| parts.get(id)) {
            c.planar = pipeline::planar_in_workpiece(geom, c.wcs_origin).map_err(|e| {
                CommandError::new(
                    code::INVALID_JOB,
                    format!("the drawing in the workpiece frame: {e}"),
                )
                .at(candidate.locate(&format!("{}/geometry/part", c.op_pointer)))
            })?;
        }
        // The plane's stock covers the drawing around the cylinder, and the tool beyond it, as
        // the wrapped plan's does (`strategy::wrap::plan_wrapped`).
        if wrap.is_some() {
            for curve in c.planar.iter().flatten() {
                let b = curve.bbox();
                c.stock.min.y = c.stock.min.y.min(b.min.y);
                c.stock.max.y = c.stock.max.y.max(b.max.y);
            }
            let d = c.tool.effective_diameter();
            c.stock.min.y -= d;
            c.stock.max.y += d;
        }
        let area = pathcraft_strategy::area::cut_area(&kind, &c)
            .map_err(|e| pipeline::drawing_error(&candidate, si, o, &parts, c.wcs_origin, e))?;
        for d in &area.diagnostics {
            let severity = match d.severity {
                pathcraft_strategy::Severity::Warning => Severity::Warning,
                pathcraft_strategy::Severity::Info => Severity::Info,
            };
            diagnostics.push(Diagnostic::new(
                severity,
                d.code,
                d.message.clone(),
                Some(candidate.locate(&d.pointer)),
            ));
        }

        let mut budget = limit;
        let mut areas = Vec::with_capacity(area.regions.len());
        for r in &area.regions {
            let outer = points(r.outer(), tol, &mut budget, limit)?;
            let holes = r
                .holes()
                .iter()
                .map(|h| points(h, tol, &mut budget, limit))
                .collect::<Result<Vec<_>, _>>()?;
            areas.push(AreaView { outer, holes });
        }
        if area.holes.len() > MAX_HOLES {
            return Err(CommandError::new(
                code::TOO_LARGE,
                format!("more than {MAX_HOLES} holes"),
            ));
        }
        let holes = area
            .holes
            .iter()
            .map(|&(curve, at, diameter): &(usize, Vec2, f64)| HoleView {
                curve,
                at: [at.x, at.y],
                diameter,
            })
            .collect();
        let h = c.heights;
        let z = match h.bottom {
            Some(b) => b + h.allowance_z.unwrap_or(0.0),
            None => h.top.unwrap_or(c.stock.max.z),
        };
        let a = area.axis.get();
        // A wrapped area laid on its cylinder by the strategy's map, outer rings then holes.
        let wrapped = match &wrap {
            None => None,
            Some(w) => {
                let rings: Vec<(Vec<pathcraft_geom::Vec2>, bool)> = areas
                    .iter()
                    .map(|r| &r.outer)
                    .chain(areas.iter().flat_map(|r| r.holes.iter()))
                    .map(|ring| {
                        (
                            ring.iter()
                                .map(|p| pathcraft_geom::Vec2::new(p[0], p[1]))
                                .collect(),
                            true,
                        )
                    })
                    .collect();
                Some(
                    crate::commands::view::WrapView::of(&id, w)
                        .laid(w, &rings, tol / 2.0)
                        .map_err(|e| CommandError::new(code::TOO_LARGE, e))?,
                )
            }
        };
        Ok(Output {
            value: RegionView {
                setup: job.setups.get(si).map(|s| s.id.clone()).unwrap_or_default(),
                op: id.clone(),
                kind: kind.name().to_owned(),
                side,
                axis: [a.x, a.y, a.z],
                z,
                wrapped,
                tool_diameter: area.tool_diameter,
                areas,
                holes,
                points: limit - budget,
                tolerance: tol,
            },
            diagnostics,
        })
    }
}

#[cfg(test)]
#[path = "region_tests.rs"]
mod tests;
