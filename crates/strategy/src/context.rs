//! What a strategy needs from a job, resolved into the setup's workpiece frame.

use crate::StrategyError;
use crate::code;
use crate::material::InProcess;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec3;
use pathcraft_job::Clearance;
use pathcraft_job::Face;
use pathcraft_job::FixtureFrame;
use pathcraft_job::FixtureShape;
use pathcraft_job::Heights;
use pathcraft_job::Job;
use pathcraft_job::ROT_IDENTITY;
use pathcraft_job::Selection;
use pathcraft_job::Side;
use pathcraft_job::StockShape;
use pathcraft_job::ToolAxis;
use pathcraft_job::WcsOrigin;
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
    /// For a `faces` selection (M2h.11): the selected face each triangle of `solid` belongs to,
    /// one entry per triangle in the mesh's order (`None`: not of a selected face). The engine
    /// reads the faces from the part's file; `None` where no faces are selected or the caller
    /// has none (a strategy that cuts by faces then refuses, never cutting the whole part).
    /// Set by the caller after `from_job`, like `planar`.
    pub faces: Option<Arc<[Option<u32>]>>,
}

impl Context {
    /// Resolves operation `op` of setup `setup`. `part_bbox` gives each part's bounding box in
    /// the job frame (after import, unit conversion and the part transform). The job must have
    /// passed `Job::validate`; checks repeated here keep a bad call from producing a toolpath.
    pub fn from_job(
        job: &Job,
        setup: usize,
        op: usize,
        part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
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
            stock,
            wcs_origin: origin,
        } = setup_frame(job, setup, part_bbox)?;
        let to_wp = |b: Aabb3| Aabb3 {
            min: b.min - origin,
            max: b.max - origin,
        };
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
            Some(p) => Some(to_wp(bbox(p, format!("{op_pointer}/geometry/part"))?).max.z),
            None => None,
        };

        let (fixtures, safe_z) = setup_clearance(s, &setup_pointer, stock, origin)?;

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

/// A setup's fixtures as boxes in the workpiece frame and its clearance height `safe_z`
/// (architecture §3), checked to lie at least 1 mm above the stock and the fixtures. `stock` is
/// in the workpiece frame and `origin` is the WCS origin in the job frame ([`setup_frame`]).
pub fn setup_clearance(
    s: &pathcraft_job::Setup,
    setup_pointer: &str,
    stock: Aabb3,
    origin: Vec3,
) -> Result<(Vec<Aabb3>, f64), StrategyError> {
    let mut top = stock.max.z;
    let mut fixtures = Vec::with_capacity(s.fixtures.len());
    for (i, f) in s.fixtures.iter().enumerate() {
        let at = format!("{setup_pointer}/fixtures/{i}");
        if f.frame == FixtureFrame::Machine {
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{at}/frame"),
                "fixtures in the machine frame are not implemented yet",
            ));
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
                "a cylindrical clearance surface needs rotary work",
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

/// Resolves setup `setup` ([`setup_frame`], then the fixtures and the clearance height);
/// `part_bbox` as for [`Context::from_job`].
pub fn setup_context(
    job: &Job,
    setup: usize,
    part_bbox: &dyn Fn(&str) -> Option<Aabb3>,
) -> Result<SetupContext, StrategyError> {
    let setup_pointer = format!("/setups/{setup}");
    let s = job.setups.get(setup).ok_or_else(|| {
        StrategyError::new(
            code::INVALID_VALUE,
            "/setups",
            format!("the job has no setup {setup}"),
        )
    })?;
    let frame = setup_frame(job, setup, part_bbox)?;
    let (fixtures, safe_z) = setup_clearance(s, &setup_pointer, frame.stock, frame.wcs_origin)?;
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

    // A rotary setup validates (crates/job, architecture §12.1); planning it comes with M6.
    if let pathcraft_job::Workholding::Rotary { .. } = s.workholding {
        return Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{setup_pointer}/workholding/rotary"),
            "planning a rotary setup is not implemented yet (roadmap M6)",
        ));
    }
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

fn v(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn side(s: Side, min: f64, max: f64) -> f64 {
    match s {
        Side::Min => min,
        Side::Max => max,
    }
}
