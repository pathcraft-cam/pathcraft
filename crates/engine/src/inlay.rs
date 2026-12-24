//! Inlays (D79): the links between operations resolved into plain operations, and the fit check
//! of each plug against its pocket.
//!
//! A plug (`vcarve.inlay`) and a clearing pocket (`pocket.clears`) store only their own values;
//! what they take from the operation they link to is derived here, before anything plans or
//! verifies a setup ([`resolve`]), so the strategies, the plan cache and the reference
//! (`pathcraft-reference`) see plain operations, which the reference judges as any other (D113):
//!
//! * the plug becomes a flat-bottom `vcarve` with the pocket's V-bit, the start depth
//!   `S = Df − glue_gap` (`Df` the pocket's floor depth below its stock top) and its floor
//!   `inlay.depth` below its own stock top, on a drawing of its own (`<plug id>#inlay`, a part
//!   no job can name): the pocket's selected regions read on the plug's part (the design placed
//!   mirrored), and the boundaries of those regions grown by `margin`. Read even-odd, that
//!   drawing's regions are the margin less the design, islands and holes in the design included;
//! * a clearing pocket takes its carving's part, selection and floor, and the wall allowance
//!   `(F − S) · tan(angle / 2)`.
//!
//! The bounds that need the stock are checked here, each at the plug's field: `glue_gap` below
//! `Df`, and the plug's floor at least `glue_gap` deeper than `S`, so the plug's board stays
//! clear of the pocket's when the walls meet.
//!
//! **Fit check.** Turned over into the pocket, the plug's face lies `S` below the pocket board's
//! surface. At the depth `u` below that surface (`0 ≤ u ≤ S`) the pocket's cavity and the
//! plug's material (inside the margin; the plug's board is cut free along it before gluing) are,
//! for a V-bit of half-angle `α` and tip radius `a`, `t = tan α`:
//!
//! * cavity: the design shrunk by `u·t` and opened by `a` (the tip cannot enter where the
//!   shrunk design is narrower than its flat);
//! * plug: the margin less the plug's regions opened by `a` and grown by `u·t`.
//!
//! With a sharp bit both are the design shrunk by `u·t`, so the walls meet with no gap; a tip flat
//! leaves the plug wider than the cavity at the design's corners. The check maps the plug's
//! material into the pocket's frame through the two parts' placements, takes what of it lies
//! outside the cavity at each sampled depth, and refuses an overlap deeper than the oracle's
//! gouge tolerance as `inlay_interference` at the plug with its place; otherwise it reports the
//! smallest gap between the walls (`inlay_fit`, an info).
//!
//! Source: the inlay geometry is the job format's (crates/job's `Inlay` and
//! `Vcarve::start_depth`, D79). The cavity and plug shapes are morphological: a V-bit at a
//! depth cuts the union of the discs that fit, so the shapes are offsets and an opening by the
//! tip radius (J. Serra, "Image Analysis and Mathematical Morphology", Academic Press 1982,
//! ch. II, opening and closing by a disc), computed with `pathcraft_geom`'s offsets and
//! boolean difference.

use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Location;
use crate::Severity;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::pipeline::load_parts;
use pathcraft_geom::Aabb3;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_geom::offset_regions;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::Operation;
use pathcraft_job::Part;
use pathcraft_job::PartFormat;
use pathcraft_job::PartSource;
use pathcraft_job::Selection;
use pathcraft_job::Vcarve;
use pathcraft_strategy::planar::Drawing;
use pathcraft_tool::Cutter;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The depths the fit check compares at, from the plug's face to the pocket board's surface.
const FIT_LEVELS: usize = 24;

/// What resolving a job's links derived: the plugs' drawings by part id and, per plug, the
/// outcome of its bounds and fit check, which the plug's setup reports.
#[derive(Debug, Default)]
pub(crate) struct Inlays {
    pub drawings: BTreeMap<String, PartGeom>,
    pub plugs: Vec<Plug>,
}

/// One plug's outcome: its setup, and its fit diagnostics or the error that stops it.
#[derive(Debug)]
pub(crate) struct Plug {
    pub setup: usize,
    pub outcome: Result<Vec<Diagnostic>, CommandError>,
}

impl Inlays {
    /// The fit diagnostics of the plugs of setup `setup`, or the first error among them.
    pub fn of_setup(&self, setup: usize) -> Result<Vec<Diagnostic>, CommandError> {
        let mut out = Vec::new();
        for p in self.plugs.iter().filter(|p| p.setup == setup) {
            out.extend(p.outcome.clone()?);
        }
        Ok(out)
    }
}

/// Whether the job links an operation to another (`vcarve.inlay`, `pocket.clears`).
pub(crate) fn has_links(job: &Job) -> bool {
    job.setups
        .iter()
        .flat_map(|s| &s.operations)
        .any(|o| match &o.kind {
            OpKind::Vcarve(v) => v.inlay.is_some(),
            OpKind::Pocket(p) => p.clears.is_some(),
            _ => false,
        })
}

/// The job with every link resolved into plain operations (see the module docs); `None` when
/// it has none, or they are resolved already. A plug whose bounds fail stays unresolved, with its error kept for
/// its setup ([`Inlays::of_setup`]); the other setups plan as usual.
pub(crate) fn resolve(ctx: &Ctx, loaded: &Loaded) -> Result<Option<Loaded>, CommandError> {
    if loaded.inlays.is_some() || !has_links(&loaded.job) {
        return Ok(None);
    }
    // The parts' own diagnostics are reported by the setup's planning, which loads them again
    // (from the session's part cache).
    let parts = load_parts(ctx, loaded, &mut Vec::new())?;
    let bbox = |id: &str| -> Option<Aabb3> { parts.get(id).map(PartGeom::bbox) };
    let mut job = loaded.job.clone();
    let mut inlays = Inlays::default();
    let tolerance = gouge_tolerance()?;
    for (si, s) in loaded.job.setups.iter().enumerate() {
        for (oi, op) in s.operations.iter().enumerate() {
            let OpKind::Vcarve(Vcarve {
                inlay: Some(link), ..
            }) = &op.kind
            else {
                continue;
            };
            ctx.checkpoint()?;
            let at = format!("/setups/{si}/operations/{oi}");
            let plug = PlugAt {
                setup: si,
                op,
                link,
                at: &at,
            };
            let outcome = match resolve_plug(ctx, loaded, &parts, &bbox, &plug) {
                Ok((resolved, part, drawing, fit)) => {
                    if let Some(slot) = job
                        .setups
                        .get_mut(si)
                        .and_then(|s| s.operations.get_mut(oi))
                    {
                        *slot = resolved;
                    }
                    inlays.drawings.insert(part.id.clone(), drawing);
                    job.parts.push(part);
                    check_fit(loaded, &fit, tolerance, &plug)
                }
                Err(e) => Err(e),
            };
            inlays.plugs.push(Plug { setup: si, outcome });
        }
    }
    // The clearing pockets, after the plugs: a pocket clearing a plug's floor takes the plug's
    // resolved values.
    let resolved_parts = |id: &str| -> Option<Aabb3> {
        inlays
            .drawings
            .get(id)
            .or_else(|| parts.get(id))
            .map(PartGeom::bbox)
    };
    let snapshot = job.clone();
    for (si, s) in job.setups.iter_mut().enumerate() {
        for (oi, op) in s.operations.iter_mut().enumerate() {
            let OpKind::Pocket(p) = &op.kind else {
                continue;
            };
            let Some(id) = p.clears.clone() else {
                continue;
            };
            let at = format!("/setups/{si}/operations/{oi}");
            // A carving left unresolved (its plug's error is its setup's) leaves its pocket
            // unresolved too, which then cannot plan either.
            if let Some(resolved) =
                resolve_clearing(loaded, &snapshot, &resolved_parts, op, &id, &at)?
            {
                *op = resolved;
            }
        }
    }
    Ok(Some(Loaded {
        job,
        path: loaded.path.clone(),
        session: loaded.session,
        inlays: Some(Arc::new(inlays)),
    }))
}

/// A plug as the job holds it.
struct PlugAt<'a> {
    setup: usize,
    op: &'a Operation,
    link: &'a pathcraft_job::Inlay,
    at: &'a str,
}

/// The shapes the fit check compares, each in its own setup's workpiece frame.
struct Fit {
    /// The pocket's selected regions (the design).
    design: Vec<Region>,
    /// The plug's regions: the margin less the design placed mirrored.
    plug: Vec<Region>,
    /// The margin: the design placed mirrored, grown by `margin`.
    margin: Vec<Region>,
    /// From the plug's workpiece frame to the pocket's (XY, row-major 2×3).
    to_pocket: [[f64; 3]; 2],
    /// The V-bit: tan of its half-angle, and its tip radius.
    t: f64,
    tip_r: f64,
    /// The plug's start depth `S`, and its stock top in its workpiece frame.
    s: f64,
    plug_top: f64,
}

/// A V-bit's tan of the half-angle and tip radius; `None` for any other cutter.
fn vbit(job: &Job, tool: &str) -> Option<(f64, f64)> {
    match job.tool(tool)?.tool.cutter {
        Cutter::Vbit { angle, tip_d, .. } => {
            Some((m::tan(m::deg_to_rad(angle / 2.0)), tip_d / 2.0))
        }
        _ => None,
    }
}

/// The plug resolved: the plain operation, its drawing's part entry and geometry, and the
/// shapes of its fit check.
fn resolve_plug(
    ctx: &Ctx,
    loaded: &Loaded,
    parts: &BTreeMap<String, PartGeom>,
    bbox: &dyn Fn(&str) -> Option<Aabb3>,
    plug: &PlugAt<'_>,
) -> Result<(Operation, Part, PartGeom, Fit), CommandError> {
    let job = &loaded.job;
    let ia = format!("{}/kind/vcarve/inlay", plug.at);
    let invalid = |field: &str, msg: String| {
        CommandError::new(code::INVALID_VALUE, msg).at(loaded.locate(&format!("{ia}/{field}")))
    };
    let strategy =
        |e: pathcraft_strategy::StrategyError| crate::pipeline::strategy_error(loaded, e);
    // The job's validation has checked the link (crates/job's `validate/links.rs`); what it
    // cannot know is read here, and anything amiss is an error at the link, never a guess.
    let pocket = job
        .find_op(&plug.link.of)
        .ok_or_else(|| invalid("of", format!("no operation `{}`", plug.link.of)))?;
    let pq = pocket.pointer();
    let Some(bottom) = pocket.op.heights.bottom else {
        return Err(invalid(
            "of",
            format!(
                "the pocket `{}` has no floor (`heights.bottom`)",
                plug.link.of
            ),
        ));
    };
    let (Some(qpart), Some(ppart)) = (job.op_part(pocket.op), job.op_part(plug.op)) else {
        return Err(invalid(
            "of",
            "the pocket's or the plug's part is not known".to_owned(),
        ));
    };
    let (
        Some(PartGeom::Drawing {
            curves: qcurves, ..
        }),
        Some(PartGeom::Drawing { curves: pcurves, z }),
    ) = (parts.get(&qpart.id), parts.get(&ppart.id))
    else {
        return Err(invalid(
            "of",
            "the pocket and the plug carve a 2D drawing".to_owned(),
        ));
    };
    let (t, tip_r) = vbit(job, &pocket.op.tool).ok_or_else(|| {
        CommandError::new(code::UNSUPPORTED, "an inlay is carved with a V-bit")
            .at(loaded.locate(&format!("{pq}/tool")))
    })?;
    let qframe = pathcraft_strategy::setup_frame(job, pocket.setup, bbox).map_err(strategy)?;
    let pframe = pathcraft_strategy::setup_frame(job, plug.setup, bbox).map_err(strategy)?;
    let df = qframe.stock.max.z - bottom;
    let g = plug.link.glue_gap;
    let s = df - g;
    let d = plug.link.depth;
    // The plug's floor within the bit's reach (its cone, at most its flutes): the plug sets no
    // `heights.bottom` of its own, so the strategy's error there would point at nothing the
    // user wrote.
    let reach = job.tool(&pocket.op.tool).and_then(|t| bit_reach(&t.tool));
    plug_bounds(df, g, d, reach, &plug.link.of, &pocket.op.tool)
        .map_err(|(field, message)| invalid(field, message))?;
    ctx.checkpoint()?;
    // The design, read with the pocket's selection: on the pocket's part in the job frame, and
    // on the plug's (the same file placed mirrored; the same curve indices).
    let design_job = regions(loaded, qcurves, &pocket.op.geometry.select, &pq)?;
    let mirrored_job = regions(loaded, pcurves, &pocket.op.geometry.select, plug.at)?;
    let limits = OffsetLimits::default();
    let geom = |e: pathcraft_geom::GeomError| {
        CommandError::new(code::INVALID_VALUE, format!("the plug's margin: {e}"))
            .at(loaded.locate(&format!("{ia}/margin")))
    };
    let margin_job = offset_regions(&mirrored_job, plug.link.margin, limits).map_err(geom)?;
    // The plug's drawing: the design's boundaries and the margin's, read even-odd.
    let mut curves: Vec<Polyline> = Vec::new();
    for r in mirrored_job.iter().chain(&margin_job) {
        curves.push(r.outer().clone());
        curves.extend(r.holes().iter().cloned());
    }
    let id = format!("{}#inlay", plug.op.id);
    let part = Part {
        id: id.clone(),
        source: PartSource {
            path: ppart.source.path.clone(),
            // The drawing is derived, never read from the file: its hash keys the plug's plan
            // (`plan_cache`), so a change of the margin or the pocket's selection plans again.
            sha256: crate::sha256::hex(format!("{curves:?}").as_bytes()),
            format: PartFormat::Dxf,
        },
        transform: pathcraft_job::IDENTITY,
        units_in_file: Default::default(),
        anchor: Default::default(),
        nest_rotations: None,
    };
    let mut op = plug.op.clone();
    op.kind = OpKind::Vcarve(Vcarve {
        flat_bottom: true,
        start_depth: s,
        inlay: None,
    });
    op.heights.bottom = Some(pframe.stock.max.z - d);
    op.geometry.part = Some(id);
    op.geometry.select = Selection::All;
    // In the workpiece frames for the fit check.
    let to_wp = |rs: &[Region], o: pathcraft_geom::Vec3| -> Result<Vec<Region>, CommandError> {
        rs.iter()
            .map(|r| translate(r, Vec2::new(-o.x, -o.y)))
            .collect::<Result<_, _>>()
            .map_err(geom)
    };
    let to_pocket =
        registration(qpart, ppart, qframe.wcs_origin, pframe.wcs_origin).ok_or_else(|| {
            invalid(
                "of",
                "the plug's part placement cannot be inverted".to_owned(),
            )
        })?;
    let plug_regions = {
        let drawing = Curves {
            curves: curves.clone(),
            at: plug.at,
        };
        pathcraft_strategy::planar::selected_regions(&drawing, &Selection::All).map_err(strategy)?
    };
    let fit = Fit {
        design: to_wp(&design_job, qframe.wcs_origin)?,
        plug: to_wp(&plug_regions, pframe.wcs_origin)?,
        margin: to_wp(&margin_job, pframe.wcs_origin)?,
        to_pocket,
        t,
        tip_r,
        s,
        plug_top: pframe.stock.max.z,
    };
    Ok((op, part, PartGeom::Drawing { curves, z: *z }, fit))
}

/// The regions of `curves` that `select` picks, as the strategies read them.
fn regions(
    loaded: &Loaded,
    curves: &[Polyline],
    select: &Selection,
    at: &str,
) -> Result<Vec<Region>, CommandError> {
    let drawing = Curves {
        curves: curves.to_vec(),
        at,
    };
    pathcraft_strategy::planar::selected_regions(&drawing, select)
        .map_err(|e| crate::pipeline::strategy_error(loaded, e))
}

/// A drawing's curves as a strategy reads them.
struct Curves<'a> {
    curves: Vec<Polyline>,
    at: &'a str,
}

impl Drawing for Curves<'_> {
    fn planar(&self) -> Option<&[Polyline]> {
        Some(&self.curves)
    }
    fn op_pointer(&self) -> &str {
        self.at
    }
}

/// A clearing pocket resolved from the carving it serves (`job` with the plugs resolved);
/// `None` while the carving is an unresolved plug.
fn resolve_clearing(
    loaded: &Loaded,
    job: &Job,
    bbox: &dyn Fn(&str) -> Option<Aabb3>,
    op: &Operation,
    id: &str,
    at: &str,
) -> Result<Option<Operation>, CommandError> {
    let ca = format!("{at}/kind/pocket/clears");
    let invalid = |msg: String| CommandError::new(code::INVALID_VALUE, msg).at(loaded.locate(&ca));
    let carving = job
        .find_op(id)
        .ok_or_else(|| invalid(format!("no operation `{id}`")))?;
    let OpKind::Vcarve(v) = &carving.op.kind else {
        return Err(invalid(format!("`{id}` is no V-carving")));
    };
    if v.inlay.is_some() {
        return Ok(None);
    }
    let (Some(bottom), true) = (carving.op.heights.bottom, v.flat_bottom) else {
        return Err(invalid(format!("`{id}` has no flat floor to clear")));
    };
    let (t, _) = vbit(job, &carving.op.tool).ok_or_else(|| {
        CommandError::new(code::UNSUPPORTED, "a V-carving carves with a V-bit")
            .at(loaded.locate(&format!("{}/tool", carving.pointer())))
    })?;
    let frame = pathcraft_strategy::setup_frame(job, carving.setup, bbox)
        .map_err(|e| crate::pipeline::strategy_error(loaded, e))?;
    let f = frame.stock.max.z - bottom;
    let allowance = (f - v.start_depth) * t;
    let mut out = op.clone();
    if let OpKind::Pocket(p) = &mut out.kind {
        p.clears = None;
    }
    // The part named, never "the job's only part": the plugs' drawings are parts of their own.
    out.geometry.part = job.op_part(carving.op).map(|p| p.id.clone());
    out.geometry.select = carving.op.geometry.select.clone();
    out.geometry.overlaps = carving.op.geometry.overlaps;
    out.heights.bottom = Some(bottom);
    out.heights.allowance_xy = Some(allowance);
    Ok(Some(out))
}

/// The map from the plug's workpiece frame to the pocket's in XY (row-major 2×3): back to the
/// drawing's file through the plug's placement, out through the pocket's. `None` when the
/// plug's placement is not invertible.
fn registration(
    pocket: &Part,
    plug: &Part,
    pocket_origin: pathcraft_geom::Vec3,
    plug_origin: pathcraft_geom::Vec3,
) -> Option<[[f64; 3]; 2]> {
    let [q0, q1, _] = pocket.transform;
    let [p0, p1, _] = plug.transform;
    let det = p0[0] * p1[1] - p0[1] * p1[0];
    if !(det.is_finite() && det != 0.0) {
        return None;
    }
    // The plug's placement inverted: file = P⁻¹ (job − t).
    let inv = [[p1[1] / det, -p0[1] / det], [-p1[0] / det, p0[0] / det]];
    // workpiece → plug job frame: + plug origin; → file: inv · (x − t_p); → pocket job frame:
    // Q · file + t_q; → pocket workpiece: − pocket origin.
    let lin = |m: [[f64; 2]; 2], n: [[f64; 2]; 2]| {
        [
            [
                m[0][0] * n[0][0] + m[0][1] * n[1][0],
                m[0][0] * n[0][1] + m[0][1] * n[1][1],
            ],
            [
                m[1][0] * n[0][0] + m[1][1] * n[1][0],
                m[1][0] * n[0][1] + m[1][1] * n[1][1],
            ],
        ]
    };
    let q = [[q0[0], q0[1]], [q1[0], q1[1]]];
    let a = lin(q, inv);
    // The constant: Q · inv · (plug_origin − t_p) + t_q − pocket_origin.
    let c = [plug_origin.x - p0[3], plug_origin.y - p1[3]];
    let ci = [
        inv[0][0] * c[0] + inv[0][1] * c[1],
        inv[1][0] * c[0] + inv[1][1] * c[1],
    ];
    let b = [
        q[0][0] * ci[0] + q[0][1] * ci[1] + q0[3] - pocket_origin.x,
        q[1][0] * ci[0] + q[1][1] * ci[1] + q1[3] - pocket_origin.y,
    ];
    let out = [[a[0][0], a[0][1], b[0]], [a[1][0], a[1][1], b[1]]];
    out.iter().flatten().all(|v| v.is_finite()).then_some(out)
}

/// The inverse of an XY affine map; `None` when singular.
fn inverse(a: [[f64; 3]; 2]) -> Option<[[f64; 3]; 2]> {
    let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    if !(det.is_finite() && det != 0.0) {
        return None;
    }
    let i = [
        [a[1][1] / det, -a[0][1] / det],
        [-a[1][0] / det, a[0][0] / det],
    ];
    Some([
        [i[0][0], i[0][1], -(i[0][0] * a[0][2] + i[0][1] * a[1][2])],
        [i[1][0], i[1][1], -(i[1][0] * a[0][2] + i[1][1] * a[1][2])],
    ])
}

fn apply(a: [[f64; 3]; 2], p: Vec2) -> Vec2 {
    Vec2::new(
        a[0][0] * p.x + a[0][1] * p.y + a[0][2],
        a[1][0] * p.x + a[1][1] * p.y + a[1][2],
    )
}

/// A closed curve through an XY affine map that keeps circles circles (a turn, a mirror, a
/// uniform scale and a move); a mirror reverses the arcs' turning.
fn map_curve(c: &Polyline, a: [[f64; 3]; 2]) -> Result<Polyline, pathcraft_geom::GeomError> {
    let flip = if a[0][0] * a[1][1] - a[0][1] * a[1][0] < 0.0 {
        -1.0
    } else {
        1.0
    };
    let vs = c
        .vertices()
        .iter()
        .map(|v| pathcraft_geom::Vertex::arc(apply(a, v.p), flip * v.bulge))
        .collect();
    Polyline::new(vs, c.is_closed())
}

fn map_region(r: &Region, a: [[f64; 3]; 2]) -> Result<Region, pathcraft_geom::GeomError> {
    Region::new(
        map_curve(r.outer(), a)?,
        r.holes()
            .iter()
            .map(|h| map_curve(h, a))
            .collect::<Result<_, _>>()?,
    )
}

fn translate(r: &Region, d: Vec2) -> Result<Region, pathcraft_geom::GeomError> {
    map_region(r, [[1.0, 0.0, d.x], [0.0, 1.0, d.y]])
}

/// `set` grown by `delta` (shrunk when negative); itself for 0.
fn grown(set: &[Region], delta: f64) -> Result<Vec<Region>, pathcraft_geom::GeomError> {
    if delta == 0.0 || set.is_empty() {
        return Ok(set.to_vec());
    }
    offset_regions(set, delta, OffsetLimits::default())
}

/// `set` opened by a disc of radius `r`: the union of the discs of that radius inside it.
fn opened(set: &[Region], r: f64) -> Result<Vec<Region>, pathcraft_geom::GeomError> {
    grown(&grown(set, -r)?, r)
}

/// The shortest distance from `p` to the boundaries of `set`.
fn boundary_distance(set: &[Region], p: Vec2) -> f64 {
    set.iter()
        .flat_map(|r| std::iter::once(r.outer()).chain(r.holes()))
        .flat_map(Polyline::segments)
        .map(|s| segment_distance(&s, p))
        .fold(f64::INFINITY, f64::min)
}

fn segment_distance(s: &pathcraft_geom::Segment, p: Vec2) -> f64 {
    match s.arc() {
        None => {
            let d = s.b - s.a;
            let len2 = d.dot(d);
            let t = if len2 > 0.0 {
                ((p - s.a).dot(d) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (s.a + d * t)).length()
        }
        Some(g) => {
            let q = p - g.center;
            let l = q.length();
            // The point of the circle nearest `p` lies on the arc when it is on the arc's side
            // of the chord (crates/geom's `Segment::arc_side`).
            let on = l > 0.0 && {
                let n = g.center + q * (g.radius / l);
                let side = (s.b - s.a).cross(n - s.a);
                if s.bulge > 0.0 {
                    side <= 0.0
                } else {
                    side >= 0.0
                }
            };
            if on {
                (l - g.radius).abs()
            } else {
                (p - s.a).length().min((p - s.b).length())
            }
        }
    }
}

/// The oracle's gouge tolerance, which the fit check reads and never changes.
fn gouge_tolerance() -> Result<f64, CommandError> {
    pathcraft_oracle::Tolerances::owner()
        .map(|t| t.gouge_mm)
        .map_err(|e| CommandError::new(code::INVALID_TOOLPATH, format!("oracle tolerances: {e}")))
}

/// The fit check (module docs): at each sampled depth, the plug's material that lies outside
/// the pocket's cavity, its deepest point refused past `tolerance`; else the smallest gap.
fn check_fit(
    loaded: &Loaded,
    fit: &Fit,
    tolerance: f64,
    plug: &PlugAt<'_>,
) -> Result<Vec<Diagnostic>, CommandError> {
    let geom = |e: pathcraft_geom::GeomError| {
        CommandError::new(code::INVALID_VALUE, format!("the inlay's fit check: {e}"))
            .at(loaded.locate(plug.at))
    };
    let back = inverse(fit.to_pocket).ok_or_else(|| {
        CommandError::new(
            code::INVALID_VALUE,
            "the plug's part placement cannot be inverted",
        )
        .at(loaded.locate(plug.at))
    })?;
    let plug_open = opened(&fit.plug, fit.tip_r).map_err(geom)?;
    // (depth below the pocket board, overlap, place in the pocket's frame)
    let mut worst: Option<(f64, f64, Vec2)> = None;
    let mut gap = f64::INFINITY;
    for k in 0..=FIT_LEVELS {
        let u = fit.s * k as f64 / FIT_LEVELS as f64;
        let cavity =
            opened(&grown(&fit.design, -u * fit.t).map_err(geom)?, fit.tip_r).map_err(geom)?;
        let carved = grown(&plug_open, u * fit.t).map_err(geom)?;
        let material = pathcraft_geom::difference(&fit.margin, &carved, OffsetLimits::default())
            .map_err(geom)?
            .iter()
            .map(|r| map_region(r, fit.to_pocket))
            .collect::<Result<Vec<_>, _>>()
            .map_err(geom)?;
        let over = pathcraft_geom::difference(&material, &cavity, OffsetLimits::default())
            .map_err(geom)?;
        for r in &over {
            for v in std::iter::once(r.outer())
                .chain(r.holes())
                .flat_map(|c| c.vertices())
            {
                let d = boundary_distance(&cavity, v.p);
                if worst.is_none_or(|(_, w, _)| d > w) {
                    worst = Some((u, d, v.p));
                }
            }
        }
        for r in &material {
            for v in std::iter::once(r.outer())
                .chain(r.holes())
                .flat_map(|c| c.vertices())
            {
                gap = gap.min(boundary_distance(&cavity, v.p));
            }
        }
    }
    let of = &plug.link.of;
    if let Some((u, d, p)) = worst.filter(|(_, d, _)| *d > tolerance) {
        let q = apply(back, p);
        // The plug's face is `S` below the pocket board's surface, so the depth `u` below
        // that surface is `S − u` below the plug's stock top.
        let z = fit.plug_top - (fit.s - u);
        let mut e = CommandError::new(
            code::INLAY_INTERFERENCE,
            format!(
                "the plug does not fit its pocket `{of}`: turned over into it, its material \
                 stands {} mm past the pocket's wall {} mm below the pocket board's surface \
                 (at ({}, {}, {}) on the plug); a V-bit with a flat tip leaves the plug wider \
                 than the pocket at the corners",
                r3(d),
                r3(u),
                r3(q.x),
                r3(q.y),
                r3(z)
            ),
        )
        .at(loaded.locate(&format!("{}/kind/vcarve/inlay", plug.at)));
        e.diagnostics.push(Diagnostic::new(
            Severity::Error,
            code::INLAY_INTERFERENCE,
            "where the plug and its pocket overlap",
            Some(Location::Point { at: [q.x, q.y, z] }),
        ));
        return Err(e);
    }
    let g = plug.link.glue_gap;
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    Ok(vec![Diagnostic::new(
        Severity::Info,
        code::INLAY_FIT,
        format!(
            "the plug fits its pocket `{of}` (start depth S = {} mm): turned over into it, the \
             walls meet with a smallest gap of {} mm, checked at {} depths; the plug's face \
             sits {g} mm above the pocket's floor and its board {} mm above the pocket's",
            r3(fit.s),
            r3(gap),
            FIT_LEVELS + 1,
            r3(plug.link.depth - fit.s)
        ),
        Some(loaded.locate(&format!("{}/kind/vcarve/inlay", plug.at))),
    )])
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// How deep the V-bit `tool` cuts: its cone, at most its flutes; `None` for a cutter without
/// a cone. A plug's floor lies within it ([`plug_bounds`]).
pub fn bit_reach(tool: &pathcraft_tool::Tool) -> Option<f64> {
    tool.cutter.cone_height().map(|h| h.min(tool.flute_length))
}

/// The plug's values against the bounds that need the pocket's stock (module docs), as the
/// engine checks them when it resolves the plug and as a front end checks them before it adds
/// one (M5.40): `df` the pocket's floor depth below its stock top, `glue_gap` and `depth` the
/// plug's, `reach` the pocket's V-bit's cutting depth (its cone, at most its flutes) where
/// known; `of` and `bit` name the pocket and its bit. The error names the plug's field
/// (`glue_gap`, `depth`) and says why.
pub fn plug_bounds(
    df: f64,
    glue_gap: f64,
    depth: f64,
    reach: Option<f64>,
    of: &str,
    bit: &str,
) -> Result<(), (&'static str, String)> {
    let g = glue_gap;
    if !(df.is_finite() && g < df) {
        return Err((
            "glue_gap",
            format!(
                "{g} mm is not below the pocket's floor depth {} mm (`{of}`): the plug's face \
                 would lie at or above the pocket board's surface",
                r3(df)
            ),
        ));
    }
    let s = df - g;
    let d = depth;
    if d - s < g {
        return Err((
            "depth",
            format!(
                "{d} mm is less than the glue gap {g} mm below the start depth S = {} mm: \
                 with the walls met, the plug's board would come within the glue gap of the \
                 pocket's; carve the plug at least {} mm deep",
                r3(s),
                r3(s + g)
            ),
        ));
    }
    if let Some(reach) = reach
        && d > reach
    {
        return Err((
            "depth",
            format!(
                "{d} mm is below the cutting depth {} mm of the V-bit `{bit}`: the plug's floor \
                 must lie within its reach",
                r3(reach)
            ),
        ));
    }
    Ok(())
}
