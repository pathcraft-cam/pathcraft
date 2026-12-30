//! Laser setups through the engine (M5.13): a setup whose operations burn with a laser
//! (`laser_line`, `laser_fill`) is planned with each operation's `LaserContext`, linked by
//! `link_laser`, posted in the controller's laser mode and verified by the oracle's laser checks
//! (`verify_laser`, oracle.md §2b). Nothing here can skip the verification (golden rule 1).
//!
//! A setup works with one head and a laser setup with one laser (`Job::validate`), so its
//! program is one laser file. Each operation arms the laser (`Item::Laser`, dynamic power) and
//! disarms it at its end; beam feeds stay as the operation gives them, and one above the
//! machine's limits is an error at the operation's feeds, never lowered (`pathcraft_linking`,
//! laser module). Laser plans are not kept in the session's plan cache: planning one reads only
//! the drawing and is quick.
//!
//! The oracle judges the program with the reader's laser mode for the machine's dialect, the
//! machine's power range and full-power S value, the laser's data, the head against the stock
//! (a laser removes nothing the oracle models, so the stock is what the head must not enter),
//! and the drawing the operations burn: the selected curves of each `laser_line` (followed on
//! centre) and the selected regions of each `laser_fill` (filled, even-odd), read from the job
//! and the drawing with the strategies' selection rules, never from the toolpaths.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::pipeline::OpSummary;
use crate::pipeline::op_part;
use crate::pipeline::planar_in_workpiece;
use crate::pipeline::strategy_error;
use crate::pipeline::summarize;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::LaserMode;
use pathcraft_ir::OpRef;
use pathcraft_job::Head;
use pathcraft_job::Machine;
use pathcraft_job::OpKind;
use pathcraft_job::Setup;
use pathcraft_linking::FeedLimits;
use pathcraft_linking::LaserLinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::FocusInput;
use pathcraft_oracle::FocusLine;
use pathcraft_oracle::FocusSurface;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_strategy::SetupContext;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::laser::LaserContext;
use pathcraft_strategy::planar;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The drawing handed to the oracle is linearised within this (mm), far below the laser track
/// tolerance (oracle.md §3), so the oracle's distances measure the program, not the chords.
const DRAWING_TOL: f64 = 0.0005;

/// The most points of the drawing handed to the oracle.
const MAX_DRAWING_POINTS: usize = 4_000_000;

/// Whether the setup's operations work with a laser (they all work with one head,
/// `Job::validate`).
pub(crate) fn is_laser_setup(s: &Setup) -> bool {
    s.operations
        .first()
        .is_some_and(|o| o.kind.head() == Head::Laser)
}

/// The laser operation `j` of setup `setup` resolved, with its drawing in the workpiece frame.
fn context(
    loaded: &Loaded,
    setup: usize,
    j: usize,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<LaserContext, CommandError> {
    let job = &loaded.job;
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let mut c =
        LaserContext::from_job(job, setup, j, &bbox).map_err(|e| strategy_error(loaded, e))?;
    let op = job
        .setups
        .get(setup)
        .and_then(|s| s.operations.get(j))
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no operation"))?;
    if let Some(p) = op_part(job, op).and_then(|id| parts.get(id)) {
        c.planar = planar_in_workpiece(p, c.wcs_origin).map_err(|e| {
            CommandError::new(
                code::INVALID_JOB,
                format!("the drawing in the workpiece frame: {e}"),
            )
            .at(loaded.locate(&format!("{}/geometry/part", c.op_pointer)))
        })?;
    }
    Ok(c)
}

fn diagnostics_of(
    loaded: &Loaded,
    from: &[pathcraft_strategy::Diagnostic],
    out: &mut Vec<Diagnostic>,
) {
    for d in from {
        let severity = match d.severity {
            pathcraft_strategy::Severity::Warning => Severity::Warning,
            pathcraft_strategy::Severity::Info => Severity::Info,
        };
        out.push(Diagnostic::new(
            severity,
            d.code,
            d.message.clone(),
            Some(loaded.locate(&d.pointer)),
        ));
    }
}

/// What the laser operations of a setup generate.
pub(crate) struct LaserBlocks {
    pub blocks: Vec<Block>,
    pub summaries: Vec<OpSummary>,
}

/// The blocks of a laser setup's enabled operations, from `start` (module note); their rapids
/// clear the machine's `keep_outs` too (D161).
#[allow(clippy::too_many_arguments)]
pub(crate) fn blocks(
    ctx: &Ctx,
    loaded: &Loaded,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
    start: Pose,
    limits: Option<&FeedLimits>,
    keep_outs: &[Aabb3],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<LaserBlocks, CommandError> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let mut at = start;
    let mut blocks = Vec::new();
    let mut summaries = Vec::new();
    for (j, op) in s.operations.iter().enumerate() {
        if !op.enabled {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                "disabled",
                format!("operation {} is disabled", op.id),
                Some(Location::Op {
                    op_id: op.id.clone(),
                }),
            ));
            continue;
        }
        ctx.checkpoint()?;
        let mut c = context(loaded, setup, j, parts)?;
        c.cancel = ctx.cancel.clone();
        c.z_feed = limits.and_then(z_feed);
        if let Some((id, kind)) = op.kind.onto() {
            let at = loaded.locate(&format!("{}/kind/{kind}/onto/part", c.op_pointer));
            c.solid = Some(onto_solid(parts, id, c.wcs_origin).map_err(|e| e.at(at))?);
        }
        let fail = |e: StrategyError| {
            crate::pipeline::drawing_error(loaded, setup, op, parts, c.wcs_origin, e)
        };
        let plan = pathcraft_strategy::laser::plan(&op.kind, &c).map_err(fail)?;
        ctx.checkpoint()?;
        diagnostics_of(loaded, &plan.diagnostics, diagnostics);
        let params = LaserLinkParams {
            op_pointer: c.op_pointer.clone(),
            safe_z: c.safe_z,
            cut: op.feeds.cut,
            plunge: op.feeds.plunge,
            clear: travel_clear(&c, parts, keep_outs),
            spot_r: c.laser.spot_d / 2.0,
        };
        let linked = pathcraft_linking::link_laser(&plan.toolpath, &params, at).map_err(fail)?;
        if let Some(limits) = limits
            && let Some((end, f, allowed, by)) =
                pathcraft_linking::beam_over_limit(&linked.items, at.p, limits)
        {
            let field = if f == op.feeds.plunge && f != op.feeds.cut {
                "plunge"
            } else {
                "cut"
            };
            return Err(fail(StrategyError::new(
                code::INVALID_VALUE,
                format!("{}/feeds/{field}", c.op_pointer),
                format!(
                    "the burning move to ({}, {}, {}) runs at {f} mm/min, above the {allowed:.1} \
                     mm/min the machine's {by} allows along it; a laser's feed is never lowered \
                     (at the same power it would burn more), so lower the operation's feed",
                    r3(end.x),
                    r3(end.y),
                    r3(end.z)
                ),
            )));
        }
        let mut items = vec![Item::Laser {
            tool: op.tool.clone(),
            mode: LaserMode::Dynamic,
        }];
        summaries.push(summarize(
            &op.id,
            plan.toolpath.chains.len(),
            at,
            &linked.items,
        ));
        items.extend(linked.items);
        items.push(Item::Laser {
            tool: op.tool.clone(),
            mode: LaserMode::Off,
        });
        at = linked.end;
        blocks.push(Block {
            source: OpRef {
                op_id: op.id.clone(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        });
    }
    Ok(LaserBlocks { blocks, summaries })
}

/// The 3D parts the enabled operations of laser setup `setup` burn onto (`onto`), in the
/// workpiece frame of origin `origin`, once each (M2l.10: playback shows their surface).
pub(crate) fn onto_solids(
    loaded: &Loaded,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
    origin: Vec3,
) -> Result<Vec<Arc<Mesh>>, CommandError> {
    let mut ids: Vec<&str> = loaded
        .job
        .setups
        .get(setup)
        .into_iter()
        .flat_map(|s| &s.operations)
        .filter(|op| op.enabled)
        .filter_map(|op| op.kind.onto().map(|(id, _)| id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter()
        .map(|id| onto_solid(parts, id, origin))
        .collect()
}

/// What a laser's rapids clear (D161, `LaserLinkParams::clear`), in the workpiece frame: the
/// stock, every 3D part of the job, the setup's fixtures and the keep-outs that stay with the
/// machine (`keep_outs`). A drawing is no material: it is left out.
fn travel_clear(
    c: &LaserContext,
    parts: &BTreeMap<String, PartGeom>,
    keep_outs: &[Aabb3],
) -> Vec<Aabb3> {
    let mut clear = vec![c.stock];
    clear.extend(parts.values().filter_map(|p| match p {
        PartGeom::Solid(m) => {
            let b = m.bbox();
            Some(Aabb3 {
                min: b.min - c.wcs_origin,
                max: b.max - c.wcs_origin,
            })
        }
        PartGeom::Drawing { .. } => None,
    }));
    clear.extend(c.fixtures.iter().copied());
    clear.extend(keep_outs.iter().copied());
    clear
}

/// The 3D part `id` a laser line is projected onto, in the workpiece frame: an error when the
/// setup's parts hold no 3D part of that id (`Job::validate` refuses that before; this is the
/// engine's own check).
pub(crate) fn onto_solid(
    parts: &BTreeMap<String, PartGeom>,
    id: &str,
    origin: Vec3,
) -> Result<Arc<Mesh>, CommandError> {
    let Some(PartGeom::Solid(m)) = parts.get(id) else {
        return Err(CommandError::new(
            code::INVALID_JOB,
            format!("part `{id}` is not a 3D part to project the curves onto"),
        ));
    };
    Ok(Arc::new(crate::pipeline::solid_in_workpiece(m, origin)?))
}

/// The fastest feed (mm/min) along the tool axis (+Z): the slowest `max_feed` of the
/// machine's linear axes along Z. `None` when none runs along Z.
fn z_feed(limits: &FeedLimits) -> Option<f64> {
    limits
        .axes
        .iter()
        .filter(|(_, dir, _)| dir.z.abs() > 1.0 - 1e-9)
        .map(|(_, _, f)| *f)
        .reduce(f64::min)
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The stock box as a closed mesh: what a laser head must not enter.
pub(crate) fn stock_mesh(stock: Aabb3) -> Result<Mesh, CommandError> {
    let (a, b) = (stock.min, stock.max);
    let v = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { a.x } else { b.x },
            if i & 2 == 0 { a.y } else { b.y },
            if i & 4 == 0 { a.z } else { b.z },
        )
    };
    let triangles = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    Mesh::new((0..8).map(v).collect(), triangles).map_err(|e| {
        CommandError::new(
            code::INVALID_JOB,
            format!("the stock as the part a laser head must not enter: {e:?}"),
        )
    })
}

/// The oracle's laser input for a laser setup (module note), with its projected lines
/// (`FocusInput`, D159): each curve of a `laser_line` with `onto` names that part's mesh in the
/// WCS, one surface per part, and carries the operation's focus tolerance, passes and focus
/// step. `None` for a spindle setup.
pub(crate) fn laser_input(
    loaded: &Loaded,
    machine: &Machine,
    setup: usize,
    parts: &BTreeMap<String, PartGeom>,
) -> Result<Option<(LaserInput, FocusInput)>, CommandError> {
    let job = &loaded.job;
    let s = job
        .setups
        .get(setup)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    if !is_laser_setup(s) {
        return Ok(None);
    }
    let Some(ml) = machine.laser else {
        return Err(CommandError::new(
            code::UNSUPPORTED,
            format!(
                "machine `{}` has no laser (its definition has no `laser`); a laser setup \
                 cannot be verified or run on it",
                machine.id
            ),
        )
        .at(loaded.locate("/machine")));
    };
    let mut head = None;
    let mut lines = Vec::new();
    let mut fills = Vec::new();
    let mut focus = FocusInput::default();
    // The surface of each `onto` part, by its id: its index in `focus.surfaces`.
    let mut surfaces: BTreeMap<String, usize> = BTreeMap::new();
    let mut budget = MAX_DRAWING_POINTS;
    let too_large = |at: &str| {
        CommandError::new(
            code::TOO_LARGE,
            format!(
                "the drawing the oracle judges the burns against holds more than \
                 {MAX_DRAWING_POINTS} points"
            ),
        )
        .at(loaded.locate(at))
    };
    let linear = |pl: &pathcraft_geom::Polyline,
                  budget: &mut usize,
                  at: &str|
     -> Result<Vec<Vec2>, CommandError> {
        let pts = pl
            .linearize(DRAWING_TOL, *budget)
            .map_err(|_| too_large(at))?;
        *budget = budget.checked_sub(pts.len()).ok_or_else(|| too_large(at))?;
        Ok(pts)
    };
    for (j, op) in s.operations.iter().enumerate() {
        if !op.enabled {
            continue;
        }
        let c = context(loaded, setup, j, parts)?;
        if head.is_none() {
            head = Some(c.laser.clone());
        }
        let geometry = format!("{}/geometry", c.op_pointer);
        let fail = |e: StrategyError| {
            crate::pipeline::drawing_error(loaded, setup, op, parts, c.wcs_origin, e)
        };
        match &op.kind {
            OpKind::LaserLine(l) => {
                let projected = match &l.onto {
                    Some(onto) => {
                        let surface = match surfaces.get(&onto.part) {
                            Some(&i) => i,
                            None => {
                                let at = loaded
                                    .locate(&format!("{}/kind/laser_line/onto/part", c.op_pointer));
                                let mesh = onto_solid(parts, &onto.part, c.wcs_origin)
                                    .map_err(|e| e.at(at))?;
                                focus.surfaces.push(FocusSurface {
                                    name: onto.part.clone(),
                                    mesh: (*mesh).clone(),
                                });
                                let i = focus.surfaces.len() - 1;
                                surfaces.insert(onto.part.clone(), i);
                                i
                            }
                        };
                        Some((surface, onto.focus_tolerance))
                    }
                    None => None,
                };
                for (_, pl) in planar::selected_curves(&c, &c.select).map_err(fail)? {
                    if let Some((surface, tolerance)) = projected {
                        focus.lines.push(FocusLine {
                            line: lines.len(),
                            surface,
                            tolerance,
                            passes: l.passes,
                            focus_step: l.focus_step,
                        });
                    }
                    let mut points = linear(pl, &mut budget, &geometry)?;
                    if pl.is_closed()
                        && let Some(&first) = points.first()
                    {
                        // The loop's closing edge, explicitly (`LaserLine::closed` closes it
                        // too; the repeated point changes nothing).
                        points.push(first);
                    }
                    lines.push(LaserLine {
                        points,
                        closed: pl.is_closed(),
                    });
                }
            }
            OpKind::LaserFill(_) => {
                for r in planar::selected_regions(&c, &c.select).map_err(fail)? {
                    for pl in std::iter::once(r.outer()).chain(r.holes()) {
                        fills.push(linear(pl, &mut budget, &geometry)?);
                    }
                }
            }
            OpKind::Facing(_)
            | OpKind::Profile(_)
            | OpKind::Pocket(_)
            | OpKind::Drill(_)
            | OpKind::Dropcutter(_)
            | OpKind::Waterline(_)
            | OpKind::Zlevel(_)
            | OpKind::Adaptive(_)
            | OpKind::Engrave(_)
            | OpKind::Vcarve(_)
            | OpKind::Chamfer(_)
            | OpKind::Thread(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => {
                return Err(CommandError::new(
                    code::UNSUPPORTED,
                    "spindle and laser operations in one setup are not implemented",
                )
                .at(loaded.locate(&format!("{}/kind", c.op_pointer))));
            }
        }
    }
    let Some(head) = head else {
        return Err(CommandError::new(
            code::INVALID_JOB,
            "the laser setup has no enabled operation",
        )
        .at(loaded.locate(&format!("/setups/{setup}/operations"))));
    };
    Ok(Some((
        LaserInput {
            head,
            s_full: ml.s_full,
            power_min: ml.power_min,
            power_max: ml.power_max,
            lines,
            fills,
        },
        focus,
    )))
}

/// The part the oracle judges a laser setup against: the stock (module note), with the note
/// that says so.
pub(crate) fn verification_part(
    context: &SetupContext,
) -> Result<(Mesh, Diagnostic), CommandError> {
    let mesh = stock_mesh(context.stock)?;
    let note = Diagnostic::new(
        Severity::Info,
        code::VERIFY_PART,
        "the laser head is judged against the stock (a laser removes nothing the oracle \
         models), and the burns against the drawing the operations select",
        None,
    );
    Ok((mesh, note))
}
