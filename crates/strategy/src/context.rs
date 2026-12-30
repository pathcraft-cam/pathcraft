//! What a strategy needs from a job, resolved into the setup's workpiece frame, or for an
//! indexed operation (architecture §12.1, M6.11) into its operation frame: the workpiece frame
//! moved by the part's motion at the operation's angle (`kin::part_motion`), where the tool axis
//! is +Z. There the stock is its bounding box (which holds at least the real material, so a plan
//! may cut air and never meets material it does not expect), the fixtures and the part's top
//! are turned with it, and `safe_z` is the clearance cylinder's tangent height above the axis.
//! Every strategy then plans as for +Z.

use crate::StrategyError;
use crate::code;
use crate::material::InProcess;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::ClearanceSurface;
use pathcraft_geom::Iso3;
use pathcraft_geom::Polyline;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_job::Clearance;
use pathcraft_job::Face;
use pathcraft_job::FixtureFrame;
use pathcraft_job::FixtureShape;
use pathcraft_job::Heights;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_job::ROT_IDENTITY;
use pathcraft_job::Selection;
use pathcraft_job::Side;
use pathcraft_job::StockShape;
use pathcraft_job::ToolAxis;
use pathcraft_job::WcsOrigin;
use pathcraft_job::Workholding;
use pathcraft_job::rotary::StockSolid;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Tool;
use std::sync::Arc;

/// The default distance of `safe_z` above the highest of stock and fixtures (architecture §3).
pub const SAFE_Z_MARGIN: f64 = 5.0;

/// One operation's inputs. Every coordinate is in the setup's workpiece frame (mm).
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    /// JSON pointer of the operation, the base of every diagnostic location.
    pub op_pointer: String,
    /// JSON pointer of the setup.
    pub setup_pointer: String,
    pub tool: Tool,
    pub tool_axis: ToolAxis,
    pub stock: Aabb3,
    /// The WCS origin in the job frame (part meshes move by minus this into the workpiece
    /// frame).
    pub wcs_origin: Vec3,
    /// The highest point of the operation's part along the tool axis, if there is a part.
    pub part_top: Option<f64>,
    pub heights: Heights,
    /// XY rapids happen at or above this height (architecture §3, rapid policy).
    pub safe_z: f64,
    /// The curves of the operation's 2D drawing, every curve of the file in the order it starts
    /// there, in the workpiece frame's XY plane. `None` for a 3D part; set by the caller after
    /// `from_job`, which reads no files.
    pub planar: Option<Vec<Polyline>>,
    /// The operation's 3D part, a closed mesh in the workpiece frame (moved by minus
    /// `wcs_origin`). `None` for a drawing or no part; set by the caller after `from_job`, like
    /// `planar`. Shared, since the operations of a setup machine one mesh.
    pub solid: Option<Arc<Mesh>>,
    /// The operation's geometry selection (architecture §3).
    pub select: Selection,
    /// Whether the operation asks for lead-ins or lead-outs (strategies then measure the room).
    pub wants_leads: bool,
    /// The radius of the operation's helix entry, if it asks for one (pockets then make room
    /// for it where a path starts without).
    pub helix_r: Option<f64>,
    /// Whether the operation links with `retract: keep_down` (strategies that can then offer
    /// links along their surface, [`crate::Link`]).
    pub keep_down: bool,
    /// The setup's in-process material before this operation: the stock after the enabled
    /// operations before it in the same setup, in order (architecture §3). `None` where the
    /// caller has none (previews); set by the caller after `from_job`, like `planar`.
    pub material: Option<Arc<InProcess>>,
    /// The command's cancellation token (`geom::cancel`, M2e.9): the strategy checks it between
    /// its long steps ([`Context::checkpoint`]) and stops with `cancelled`. Never set by
    /// default; it changes no result.
    pub cancel: Cancel,
    /// The setup's fixtures (clamps, vise jaws, architecture §3) as boxes in the workpiece frame.
    /// `safe_z` lies above them all; a strategy that sends the tool down beside the stock keeps
    /// it out of them (`zlevel`'s adaptive levels).
    pub fixtures: Vec<Aabb3>,
    /// The highest factor on the operation's cut feed at which the machine runs a cutting
    /// move: its `max_cut` over the cut feed. A strategy that weighs its moves by their feed
    /// (`adaptive::cost`) counts a move's feed scale no higher than this, as the machine runs
    /// it. A path feed, the same for any tool axis. `None` where the caller knows no machine,
    /// and for an operation that does not read it (`reads_feed_cap`); set by the caller after
    /// `from_job`, like `planar`.
    pub feed_cap: Option<f64>,
    /// For a `faces` selection (M2h.12): the selection entry each triangle of `solid` belongs
    /// to, one per triangle in the mesh's order (`None`: not of a selected face); an entry is a
    /// STEP part's face index, or for a mesh the triangle that names its planar face. The
    /// engine reads the faces from the part's file; `None` where no faces are selected or the
    /// caller has none (a strategy that cuts by faces then refuses, never cutting the whole
    /// part). Set by the caller after `from_job`, like `planar`.
    pub faces: Option<Arc<[Option<u32>]>>,
    /// For a `thread` on a 3D part's faces (D139, M5.54): the cylinder the faces lie on and
    /// the heights the thread runs between, as the engine checked them
    /// (`engine::faces::thread_target`). `None` for a thread on a drawing's circles and every
    /// other operation. Set by the caller after `from_job`, like `planar`.
    pub thread_faces: Option<crate::thread::ThreadOnFaces>,
    /// For an `edges` selection (D137, M2j.16): the STEP part's B-rep edges and its faces' runs
    /// of triangles, in the import's order (M2j.13), over `solid`'s vertices and triangles. The
    /// engine reads them from the part's file; `None` where no edges are selected or the caller
    /// has none (a strategy that cuts by edges then refuses). Set by the caller after
    /// `from_job`, like `planar`.
    pub part_edges: Option<Arc<PartEdges>>,
}

/// A STEP part's B-rep edges and the runs of its faces' triangles (M2j.13), as the import gives
/// them: an edge's vertices index the part's mesh (a placement keeps them), its faces index the
/// runs, face `k` the `face_runs[k]` triangles after the runs before it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartEdges {
    pub edges: Vec<PartEdge>,
    pub face_runs: Vec<usize>,
}

/// One B-rep edge of a STEP part: its chain of the mesh's vertices (closed when it ends where it
/// starts) and the faces whose bounds use it, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartEdge {
    pub vertices: Vec<u32>,
    pub faces: Vec<usize>,
}

/// `(part, height)` → the largest `height` of the part's vertices (job frame), `None` for a part
/// without vertices ([`Context::from_job_parts`]).
pub type PartTopBy<'a> = dyn Fn(&str, &dyn Fn(Vec3) -> f64) -> Option<f64> + 'a;

impl Context {
    /// Resolves operation `op` of setup `setup` without the machine: [`Self::from_job_on`]
    /// with none, so a rotary setup (its clearance cylinder and the operation frame need the
    /// machine's chain) is `unsupported_axis_mode`.
    pub fn from_job(
        job: &Job,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
    ) -> Result<Context, StrategyError> {
        Self::from_job_on(job, None, setup, op, part_bbox)
    }

    /// Resolves operation `op` of setup `setup` on `machine` (the job's), in the operation's
    /// frame ([`operation_motion`]; the workpiece frame for a fixed axis). `part_bbox` gives
    /// each part's bounding box in the job frame (after import, unit conversion and the part
    /// transform). The job must have passed `Job::validate`; checks repeated here keep a bad
    /// call from producing a toolpath. In a turned operation frame the part's top is that of its
    /// bounding box turned there, an upper bound; [`Self::from_job_parts`] gives the exact one.
    pub fn from_job_on(
        job: &Job,
        machine: Option<&Machine>,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
    ) -> Result<Context, StrategyError> {
        Self::from_job_parts(job, machine, setup, op, part_bbox, &|_, _| None)
    }

    /// [`Self::from_job_on`] with the part's exact top in a turned operation frame:
    /// `part_top_by(part, height)` gives the largest `height` of the part's vertices (job
    /// frame), `None` for a part without them (a drawing, which a 2D operation reads in its
    /// operation frame unturned, D65) or one it does not know. A turned box's top over-estimates
    /// a part that is not a box (a hex bar at 60°: its box's corner); a fixed axis, whose frame
    /// is the workpiece frame, keeps the box's top, which is exact there.
    pub fn from_job_parts(
        job: &Job,
        machine: Option<&Machine>,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
        part_top_by: &PartTopBy<'_>,
    ) -> Result<Context, StrategyError> {
        let setup_pointer = format!("/setups/{setup}");
        let s = job.setups.get(setup).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                "/setups",
                format!("the job has no setup {setup}"),
            )
        })?;
        let op_pointer = format!("{setup_pointer}/operations/{op}");
        let o = s.operations.get(op).ok_or_else(|| {
            StrategyError::new(
                code::INVALID_VALUE,
                format!("{setup_pointer}/operations"),
                format!("setup {} has no operation {op}", s.id),
            )
        })?;
        // A laser operation is planned with its own context (`laser::LaserContext`): it has no
        // cutter to stand in this one's `tool`.
        if o.kind.head() == pathcraft_job::Head::Laser {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op_pointer}/kind"),
                format!(
                    "operation `{}` ({}) is a laser operation; it is planned with a laser's \
                     context, not a cutter's",
                    o.id,
                    o.kind.name()
                ),
            ));
        }
        // A spindle operation given a laser, or a laser operation given a cutter: never
        // planned with the wrong head (`pathcraft_job::head_problem`).
        if let Some(message) = job.operation_head_problem(o) {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op_pointer}/tool"),
                message,
            ));
        }
        // A cutter the operation's kind does not cut with (`pathcraft_job::cutter_problem`):
        // never planned as another shape.
        if let Some(message) = job.operation_cutter_problem(o) {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op_pointer}/tool"),
                message,
            ));
        }
        let tool = job
            .tool(&o.tool)
            .ok_or_else(|| {
                StrategyError::new(
                    code::UNKNOWN_REFERENCE,
                    format!("{op_pointer}/tool"),
                    format!("no tool `{}`", o.tool),
                )
            })?
            .tool
            .clone();
        let SetupFrame {
            stock: _,
            wcs_origin: origin,
        } = setup_frame(job, setup, part_bbox)?;
        let motion = operation_motion(job, machine, setup, op)?;
        let stock = stock_in_frame(job, setup, part_bbox, origin, &motion)?;
        let to_wp = |b: Aabb3| turned_box(b.min - origin, b.max - origin, &motion);
        let bbox = |part: &str, at: String| {
            part_bbox(part).ok_or_else(|| {
                StrategyError::new(
                    code::UNKNOWN_REFERENCE,
                    at,
                    format!("no geometry for part `{part}`"),
                )
            })
        };

        // Engraved text (D78) reads no part.
        let part = job.operation_part(o).map(str::to_owned);
        let part_top = match &part {
            Some(p) => {
                let boxed = to_wp(bbox(p, format!("{op_pointer}/geometry/part"))?).max.z;
                if motion == Iso3::IDENTITY {
                    Some(boxed)
                } else {
                    // The vertices turned into the frame: never above the box's top.
                    let height = |q: Vec3| motion.point(q - origin).z;
                    Some(
                        part_top_by(p, &height)
                            .filter(|t| t.is_finite())
                            .map_or(boxed, |t| t.min(boxed)),
                    )
                }
            }
            None => None,
        };

        let (fixtures, safe_z) =
            clearance_in_frame(job, machine, setup, stock, origin, &motion, part_bbox)?;

        Ok(Context {
            op_pointer,
            setup_pointer,
            tool,
            tool_axis: o.tool_axis.clone(),
            stock,
            wcs_origin: origin,
            part_top,
            heights: o.heights,
            safe_z,
            planar: None,
            solid: None,
            select: o.geometry.select.clone(),
            wants_leads: o.linking.lead_in.is_some() || o.linking.lead_out.is_some(),
            helix_r: match o.linking.entry {
                pathcraft_job::Entry::Helix { r, .. } => Some(r),
                _ => None,
            },
            keep_down: o.linking.retract == pathcraft_job::Retract::KeepDown,
            material: None,
            feed_cap: None,
            faces: None,
            thread_faces: None,
            part_edges: None,
            cancel: Cancel::never(),
            fixtures,
        })
    }

    /// A checkpoint of the operation's planning: `cancelled` at the operation once its token is
    /// set.
    #[track_caller]
    pub fn checkpoint(&self) -> Result<(), StrategyError> {
        checkpoint(&self.cancel, &self.op_pointer)
    }
}

/// A setup's workpiece-frame fixtures as boxes in the workpiece frame and its clearance height
/// `safe_z` (architecture §3), checked to lie at least 1 mm above the stock and those fixtures. `stock` is
/// in the workpiece frame and `origin` is the WCS origin in the job frame ([`setup_frame`]).
pub fn setup_clearance(
    s: &pathcraft_job::Setup,
    setup_pointer: &str,
    stock: Aabb3,
    origin: Vec3,
) -> Result<(Vec<Aabb3>, f64), StrategyError> {
    let mut top = stock.max.z;
    let mut fixtures = Vec::with_capacity(s.fixtures.len());
    for f in &s.fixtures {
        // A machine-frame fixture is placed through the WCS origin in machine coordinates, which
        // only the machine gives: linking keeps the rapids out of it (`pathcraft_linking`'s
        // keep-outs, placed by the engine) and the oracle judges every move against it.
        if f.frame == FixtureFrame::Machine {
            continue;
        }
        match f.shape {
            FixtureShape::Box { min, max } => {
                top = top.max(max[2] - origin.z);
                let (a, b) = (
                    Vec3::new(min[0], min[1], min[2]),
                    Vec3::new(max[0], max[1], max[2]),
                );
                fixtures.push(Aabb3 {
                    min: a.min(b) - origin,
                    max: a.max(b) - origin,
                });
            }
        }
    }
    let safe_z = match s.clearance {
        Clearance::Plane {
            safe_z: Some(z), ..
        } => z,
        Clearance::Plane { safe_z: None, .. } => top + SAFE_Z_MARGIN,
        Clearance::Cylinder { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{setup_pointer}/clearance/cylinder"),
                "a cylindrical clearance surface is resolved with the machine's rotary axis \
                 (`setup_context_on`, `Context::from_job_on`)",
            ));
        }
    };
    if safe_z < top + 1.0 {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{setup_pointer}/clearance/plane/safe_z"),
            format!(
                "safe_z {safe_z} must be at least 1 mm above the stock and fixtures (top {top})"
            ),
        ));
    }
    Ok((fixtures, safe_z))
}

/// What a setup's operations share, resolved without any of them: the stock and fixtures in
/// the workpiece frame, the WCS origin and the clearance height. A setup's program starts on its
/// clearance surface above the WCS origin (architecture §4), whichever head its operations work
/// with.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupContext {
    /// JSON pointer of the setup.
    pub setup_pointer: String,
    pub stock: Aabb3,
    /// The WCS origin in the job frame.
    pub wcs_origin: Vec3,
    /// XY rapids happen at or above this height (architecture §3, rapid policy).
    pub safe_z: f64,
    /// The setup's fixtures as boxes in the workpiece frame.
    pub fixtures: Vec<Aabb3>,
}

/// Resolves setup `setup` without the machine: [`setup_context_on`] with none.
pub fn setup_context(
    job: &Job,
    setup: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<SetupContext, StrategyError> {
    setup_context_on(job, None, setup, part_bbox)
}

/// Resolves setup `setup` on `machine` ([`setup_frame`], then the fixtures and the clearance
/// height); `part_bbox` as for [`Context::from_job`]. A rotary setup is resolved at the angle 0
/// of its joint, where its program starts (`safe_z` the clearance cylinder's tangent height).
pub fn setup_context_on(
    job: &Job,
    machine: Option<&Machine>,
    setup: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<SetupContext, StrategyError> {
    let setup_pointer = format!("/setups/{setup}");
    let frame = setup_frame(job, setup, part_bbox)?;
    let (fixtures, safe_z) = clearance_in_frame(
        job,
        machine,
        setup,
        frame.stock,
        frame.wcs_origin,
        &Iso3::IDENTITY,
        part_bbox,
    )?;
    Ok(SetupContext {
        setup_pointer,
        stock: frame.stock,
        wcs_origin: frame.wcs_origin,
        safe_z,
        fixtures,
    })
}

/// A checkpoint on `cancel`: `cancelled` at `pointer` once it is set.
#[track_caller]
pub fn checkpoint(cancel: &Cancel, pointer: &str) -> Result<(), StrategyError> {
    cancel.check().map_err(|_| cancelled(pointer))
}

/// The error of an operation stopped by its cancellation token.
pub fn cancelled(pointer: &str) -> StrategyError {
    StrategyError::new(
        code::CANCELLED,
        pointer,
        "the calculation was cancelled; nothing of it was kept",
    )
}

/// A setup's stock and coordinate origin, which need no operation (architecture §3): the
/// stock box in the setup's workpiece frame and the WCS origin in the job frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetupFrame {
    /// The stock's bounding box in the workpiece frame (mm).
    pub stock: Aabb3,
    /// The WCS origin in the job frame (part meshes move by minus this into the workpiece
    /// frame).
    pub wcs_origin: Vec3,
}

/// Resolves the stock and the WCS origin of setup `setup`, as [`Context::from_job`] does for
/// each of its operations; `part_bbox` as there. A stock or frame v1 cannot machine (a
/// cylinder, a stock from a mesh, a rotated workpiece frame) is an error, never a box or an
/// unrotated frame in its place (rule 7).
pub fn setup_frame(
    job: &Job,
    setup: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<SetupFrame, StrategyError> {
    let setup_pointer = format!("/setups/{setup}");
    let s = job.setups.get(setup).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            "/setups",
            format!("the job has no setup {setup}"),
        )
    })?;
    let bbox = |part: &str, at: String| {
        part_bbox(part).ok_or_else(|| {
            StrategyError::new(
                code::UNKNOWN_REFERENCE,
                at,
                format!("no geometry for part `{part}`"),
            )
        })
    };

    let shape_at = format!("{setup_pointer}/stock/shape");
    let stock = match &s.stock.shape {
        StockShape::Box { min, max } => Aabb3 {
            min: v(*min),
            max: v(*max),
        },
        StockShape::FromPart { part, offset } => {
            let b = bbox(part, format!("{shape_at}/from_part/part"))?;
            let o = Vec3::new(*offset, *offset, *offset);
            Aabb3 {
                min: b.min - o,
                max: b.max + o,
            }
        }
        // Round stock on the rotary axis (D117): its bounding box here, its round section where
        // the material is read (`material`). On the table it needs rotary work.
        StockShape::Cylinder { .. } if matches!(s.workholding, Workholding::Rotary { .. }) => {
            let (lo, hi) = StockSolid::of(&s.stock.shape)
                .map(|c| c.bbox())
                .ok_or_else(|| {
                    StrategyError::new(
                        code::INVALID_VALUE,
                        format!("{shape_at}/cylinder"),
                        "no stock",
                    )
                })?;
            Aabb3 {
                min: v(lo),
                max: v(hi),
            }
        }
        StockShape::Cylinder { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{shape_at}/cylinder"),
                "cylinder stock needs rotary work",
            ));
        }
        StockShape::FromMesh { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{shape_at}/from_mesh"),
                "stock from a mesh is not implemented yet",
            ));
        }
    };

    let wcs_at = format!("{setup_pointer}/wcs");
    if s.wcs.orientation != ROT_IDENTITY {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{wcs_at}/orientation"),
            "a rotated workpiece frame is not implemented yet",
        ));
    }
    let origin = match &s.wcs.origin {
        WcsOrigin::StockCorner { x, y, z } => Vec3::new(
            side(*x, stock.min.x, stock.max.x),
            side(*y, stock.min.y, stock.max.y),
            match z {
                Face::Top => stock.max.z,
                Face::Bottom => stock.min.z,
            },
        ),
        WcsOrigin::StockTopCenter => Vec3::new(
            (stock.min.x + stock.max.x) / 2.0,
            (stock.min.y + stock.max.y) / 2.0,
            stock.max.z,
        ),
        WcsOrigin::PartPoint { part, point } => {
            bbox(part, format!("{wcs_at}/origin/part_point/part"))?;
            v(*point)
        }
        WcsOrigin::Explicit(p) => v(*p),
    };
    Ok(SetupFrame {
        stock: Aabb3 {
            min: stock.min - origin,
            max: stock.max - origin,
        },
        wcs_origin: origin,
    })
}

/// The rigid motion from the workpiece frame of setup `setup` into the operation frame of its
/// operation `op` (architecture §12.1): the identity for a fixed tool axis (a fixed axis other
/// than +Z is refused by the strategy, `fixed_axis`); `unsupported_axis_mode` for a wrapped or
/// simultaneous one, which turns as it cuts and has no single frame; for an
/// indexed one, the part's motion `kin::part_motion` at the operation's angle of the setup's
/// rotary joint, on the setup's chain (`Machine::setup_chain`: the joint turns about the WCS
/// origin, D63). An indexed axis on a table setup, without the machine, or on a chain without
/// exactly that one part-side rotary joint is `unsupported_axis_mode`, never +Z (rule 7).
pub fn operation_motion(
    job: &Job,
    machine: Option<&Machine>,
    setup: usize,
    op: usize,
) -> Result<Iso3, StrategyError> {
    let s = job.setups.get(setup).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            "/setups",
            format!("the job has no setup {setup}"),
        )
    })?;
    let o = s.operations.get(op).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("/setups/{setup}/operations"),
            format!("setup {} has no operation {op}", s.id),
        )
    })?;
    let axis_at = format!("/setups/{setup}/operations/{op}/tool_axis");
    let joints = match &o.tool_axis {
        ToolAxis::Fixed(_) => return Ok(Iso3::IDENTITY),
        ToolAxis::Indexed { joints } => joints,
        // The axis turns while it cuts: no one frame holds the operation, and it is never read
        // as +Z (rule 7).
        ToolAxis::Wrapped { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{axis_at}/wrapped"),
                "a wrapped operation turns the part as it cuts and has no single operation \
                 frame; wrapped operations are not implemented yet",
            ));
        }
        ToolAxis::Simultaneous { .. } => {
            return Err(StrategyError::new(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{axis_at}/simultaneous"),
                "a simultaneous tool axis turns as it cuts and has no single operation frame; \
                 simultaneous tool axes are not implemented yet",
            ));
        }
    };
    let at = format!("{axis_at}/indexed");
    let axis_mode = |msg: String| StrategyError::new(code::UNSUPPORTED_AXIS_MODE, at.clone(), msg);
    let Workholding::Rotary { joint, .. } = &s.workholding else {
        return Err(axis_mode(
            "an indexed tool axis needs rotary workholding; a table setup machines with +Z only"
                .to_owned(),
        ));
    };
    let Some(machine) = machine else {
        return Err(axis_mode(
            "an indexed operation is resolved on the machine's kinematic chain, and none is given"
                .to_owned(),
        ));
    };
    let chain = machine
        .setup_chain(&s.workholding, None)
        .map_err(|e| axis_mode(format!("the setup's kinematic chain: {}", e.message)))?;
    let r = chain
        .single_part_rotary()
        .filter(|&i| chain.joints().get(i).is_some_and(|j| &j.name == joint))
        .ok_or_else(|| {
            axis_mode(format!(
                "the machine's chain has no single part-side rotary joint `{joint}` to index"
            ))
        })?;
    let deg = match (joints.len(), joints.get(joint)) {
        (1, Some(&d)) => d,
        _ => {
            return Err(axis_mode(format!(
                "an indexed operation gives the angle of `{joint}`, and only it"
            )));
        }
    };
    let mut q = vec![0.0; chain.joints().len()];
    if let Some(slot) = q.get_mut(r) {
        *slot = deg.to_radians();
    }
    pathcraft_kin::part_motion(&chain, &pathcraft_kin::Joints(q)).map_err(|e| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{at}/joints/{joint}"),
            format!("the operation frame at {deg}°: {e:?}"),
        )
    })
}

/// The axis of setup `setup`'s rotary joint in its workpiece frame, for the material carried
/// across its index positions (`material::Carried`, architecture §12.1): the joint's direction
/// and its pivot on the setup's chain (`Machine::setup_chain`: the WCS origin lies on the axis,
/// D63). `None` for table workholding, without the machine, or on a chain without exactly that
/// one part-side rotary joint (an indexed operation is refused there, `operation_motion`).
pub fn rotary_axis(
    job: &Job,
    machine: Option<&Machine>,
    setup: usize,
) -> Option<crate::material::JointAxis> {
    let s = job.setups.get(setup)?;
    let Workholding::Rotary { joint, .. } = &s.workholding else {
        return None;
    };
    let chain = machine?.setup_chain(&s.workholding, None).ok()?;
    let j = chain
        .single_part_rotary()
        .and_then(|i| chain.joints().get(i))
        .filter(|j| &j.name == joint)?;
    match j.kind {
        pathcraft_kin::JointKind::Rotary { pivot, .. } => Some(crate::material::JointAxis {
            point: pivot,
            dir: j.dir,
        }),
        pathcraft_kin::JointKind::Linear { .. } => None,
    }
}

/// The round stock of setup `setup` (D117) in the frame `motion` turns its workpiece frame
/// into (`origin` the WCS origin in the job frame), for the in-process material's round section
/// (`InProcess::with_round`); `None` for any other stock.
pub fn round_stock(
    job: &Job,
    setup: usize,
    origin: Vec3,
    motion: &Iso3,
) -> Option<crate::material::Round> {
    let StockShape::Cylinder {
        axis,
        center,
        radius,
        length,
    } = job.setups.get(setup)?.stock.shape
    else {
        return None;
    };
    Some(crate::material::Round {
        center: motion.point(v(center) - origin),
        axis: UnitVec3::new(motion.vector(v(axis)))?,
        radius,
        length,
    })
}

/// The bounding box of the box `min`..`max` turned by `motion`.
fn turned_box(min: Vec3, max: Vec3, motion: &Iso3) -> Aabb3 {
    if *motion == Iso3::IDENTITY {
        return Aabb3 { min, max };
    }
    let corners = (0..8).map(|i| {
        motion.point(Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        ))
    });
    let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for c in corners {
        lo = lo.min(c);
        hi = hi.max(c);
    }
    Aabb3 { min: lo, max: hi }
}

/// The stock's bounding box in the frame `motion` turns the workpiece frame into: a box's
/// corners turned, a cylinder's own bounding box about its turned axis (exact, not that of its
/// box).
fn stock_in_frame(
    job: &Job,
    setup: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
    origin: Vec3,
    motion: &Iso3,
) -> Result<Aabb3, StrategyError> {
    let frame = setup_frame(job, setup, part_bbox)?;
    let shape = job.setups.get(setup).map(|s| &s.stock.shape);
    if let Some(StockShape::Cylinder {
        axis,
        center,
        radius,
        length,
    }) = shape
        && *motion != Iso3::IDENTITY
    {
        let a = motion.vector(v(*axis));
        let c = motion.point(v(*center) - origin);
        let (lo, hi) = StockSolid::Cylinder {
            axis: [a.x, a.y, a.z],
            center: [c.x, c.y, c.z],
            radius: *radius,
            length: *length,
        }
        .bbox();
        return Ok(Aabb3 {
            min: v(lo),
            max: v(hi),
        });
    }
    Ok(turned_box(frame.stock.min, frame.stock.max, motion))
}

/// The fixtures (boxes in the frame) and `safe_z` of setup `setup` in the frame `motion` turns
/// its workpiece frame into; `stock` is already in that frame. A plane clearance is
/// [`setup_clearance`]'s (a table setup, whose motion is the identity). A clearance cylinder
/// (D64, its radii's defaults filled in by `Job::cylinder_radii`) is the plane of its tangent
/// height across the +Z tool axis there, `safe_r` above the axis (architecture §12.1).
fn clearance_in_frame(
    job: &Job,
    machine: Option<&Machine>,
    setup: usize,
    stock: Aabb3,
    origin: Vec3,
    motion: &Iso3,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<(Vec<Aabb3>, f64), StrategyError> {
    let setup_pointer = format!("/setups/{setup}");
    let s = job.setups.get(setup).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            "/setups",
            format!("the job has no setup {setup}"),
        )
    })?;
    let Clearance::Cylinder { .. } = s.clearance else {
        return setup_clearance(s, &setup_pointer, stock, origin);
    };
    let at = format!("{setup_pointer}/clearance/cylinder");
    let axis_mode = |msg: String| StrategyError::new(code::UNSUPPORTED_AXIS_MODE, at.clone(), msg);
    let Some(machine) = machine else {
        return Err(axis_mode(
            "a cylindrical clearance surface is resolved on the machine's rotary axis, and no \
             machine is given"
                .to_owned(),
        ));
    };
    let job_stock = match StockSolid::of(&s.stock.shape) {
        Some(st) => st,
        None => {
            // A stock from a part's box: its box in the job frame.
            let f = setup_frame(job, setup, part_bbox)?;
            let (lo, hi) = (f.stock.min + origin, f.stock.max + origin);
            StockSolid::Box {
                min: [lo.x, lo.y, lo.z],
                max: [hi.x, hi.y, hi.z],
            }
        }
    };
    let radii = job
        .cylinder_radii(setup, machine, &job_stock)
        .ok_or_else(|| {
            axis_mode("a clearance cylinder needs rotary workholding on a rotary axis".to_owned())
        })?
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, at.clone(), e.message))?;
    let (dir, _) = pathcraft_job::rotary::setup_axis(s, machine).ok_or_else(|| {
        axis_mode("the setup's joint is no rotary axis of the machine".to_owned())
    })?;
    let axis = UnitVec3::new(motion.vector(v(dir)))
        .ok_or_else(|| axis_mode("the rotary axis has no direction".to_owned()))?;
    // The axis runs through the WCS origin (D63), the workpiece frame's origin.
    let surface = ClearanceSurface::cylinder(motion.point(Vec3::ZERO), axis, radii.safe_r)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, at.clone(), format!("{e:?}")))?;
    let safe_z = surface.tangent_height(UnitVec3::Z).map_err(|e| {
        axis_mode(format!(
            "the clearance cylinder across the tool axis: {e:?}"
        ))
    })?;
    let mut fixtures = Vec::with_capacity(s.fixtures.len());
    for f in &s.fixtures {
        // A machine-frame fixture does not turn with the part; linking keeps the rapids out of it
        // in each operation frame (as in `setup_clearance`).
        if f.frame == FixtureFrame::Machine {
            continue;
        }
        let FixtureShape::Box { min, max } = f.shape;
        let (a, b) = (v(min), v(max));
        fixtures.push(turned_box(a.min(b) - origin, a.max(b) - origin, motion));
    }
    Ok((fixtures, safe_z))
}

fn v(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn side(s: Side, min: f64, max: f64) -> f64 {
    match s {
        Side::Min => min,
        Side::Max => max,
    }
}
