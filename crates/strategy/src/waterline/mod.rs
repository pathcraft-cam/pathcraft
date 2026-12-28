//! Waterline finishing: at each level, closed loops of the cutter-location surface at that
//! height, the places where the cutter with its tip at the level touches the part without
//! entering it.
//!
//! Source: the cutter-location surface is the drop-cutter's (inverse tool offset, B. K. Choi,
//! R. B. Jerard, "Sculptured Surface Machining: Theory and Applications", Kluwer 1998, as in
//! `pathcraft_mesh::dropcutter`), and a waterline is its contour at the level, traced through a
//! CL-net (S. C. Park, "Tool-path generation for Z-constant contour machining", Computer-Aided
//! Design 35(1), 2003; `net`). The loops are made exact and safe by subdivision against an
//! interference test of every straight move (`refine`): the cutter location along a segment is
//! the maximum of functions that are concave per triangle, so a segment is certified clear
//! without sampling (`DropCutter::above_along`). Allowance: the cutter grown by a ball of the
//! smaller allowance and by a cylinder of the rest (the Minkowski sum keeps every supported
//! shape a flat, ball or bull-nose end mill; Choi and Jerard's offset-cutter view of an offset
//! surface).
//!
//! Three cutters of one shape, each the one before grown in the plane, fix the margins:
//!
//! * the *base* cutter: the tool grown by the allowance, its tip `allowance_z` below the tool's;
//! * the *check* cutter: the base grown by `WALL_MARGIN` in the plane, its tip a further
//!   `Z_MARGIN` lower. Every move must keep it out of the part. The posts round coordinates to
//!   0.001 mm, moving a point by up to 0.0007 mm in the plane and 0.0005 mm in height; the
//!   check cutter covers the tool at every such position, so no posted move takes the tool
//!   closer to the part than the allowance;
//! * the *vertex* cutter: the check cutter grown by another `WALL_MARGIN`. The loop vertices
//!   lie on its boundary, `WALL_MARGIN` clear of the check cutter's, which leaves each move
//!   room to sag inside the vertex cutter's boundary before it reaches the check cutter's.
//!
//! A loop therefore lies between 0.001 and 0.002 mm (in the plane) outside the base cutter's
//! exact contour, plus what lowering the tip by 0.0005 mm moves it on a slope.
//!
//! **Keep-down links** (`retract: keep_down`): each loop is entered at its vertex nearest to
//! where the loop before it ended, so a level starts near the previous level's end, and between
//! two loops within the keep-down budget the strategy offers a link along the drop-cutter surface
//! of the part plus the allowance (`dropcutter::links`), which replaces the loop's exit. Where
//! that surface would take the link below the lower loop (beside a near-vertical wall) and the
//! next loop lies on the next level, the link runs across at the upper level, certified clear
//! like a loop's move, and straight down onto the next loop (`level_links`). A link joins two
//! loops of one level or of consecutive levels only: where a slope limit leaves levels out
//! between them, they retract.
//!
//! `refine` adds vertices where a move would touch the part; `tighten` adds them where a move
//! passes inside the boundary (the chord across an inside corner of the free space), until
//! every move's middle lies within `tighten::TIGHT` of it, and names the moves that stay slack.

mod faces;
mod narrow;
mod net;
mod refine;
mod spacing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_corners;
#[cfg(test)]
mod tests_faces;
mod tighten;

use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::WALL_MARGIN;
use crate::code;
use crate::contact::ContactMask;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::fixed_axis;
use crate::slope::SlopeRange;
use crate::zlevel::slice;
use narrow::Finder;
use narrow::Room;
use net::Cutters;
use net::Net;
use net::PlaceError;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_job::CutDirection;
use pathcraft_job::Selection;
use pathcraft_job::Slope;
use pathcraft_job::WaterlineOrder;
use pathcraft_mesh::Bvh;
use pathcraft_mesh::DropError;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Cutter;
use refine::Probe;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use tighten::Around;
use tighten::Slack;

/// How far (mm) the check cutter's tip lies below the base cutter's: the posts' rounding of a
/// height to 0.001 mm.
pub const Z_MARGIN: f64 = 0.0005;
/// The net's spacing as a fraction of the tool radius (before the limits below).
pub const NET_FRACTION: f64 = 1.0 / 4.0;
/// The net's spacing (mm) at least and at most.
pub const NET_MIN: f64 = 0.01;
pub const NET_MAX: f64 = 2.0;
/// The most nodes a net may have; a larger stock gets a coarser net (an info says so).
pub const MAX_NET_NODES: usize = 4_000_000;
/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = crate::pocket::MAX_LEVELS;
/// Points of all loops together at most.
pub const MAX_POINTS: usize = 20_000_000;
/// Two levels closer than this (mm) are one.
const SAME_LEVEL: f64 = 1e-6;
/// A facet whose heights differ by at most this (mm) is horizontal: a flat level's floor, and
/// nothing a stepover along the surface spaces levels for (`spacing`).
pub(crate) const FLAT_SPAN: f64 = 1e-9;
/// Unresolved features closer than this many tool radii are one place.
const SAME_PLACE: f64 = 1.0;
/// At most this many places are reported one by one; the rest are counted.
pub(crate) const MAX_REPORTED: usize = 20;

/// The parameters of a waterline operation. Heights (`top`, `bottom`, `step_down`,
/// `allowance_xy`, `allowance_z`) come from the operation's `heights`.
#[derive(Debug, Clone, PartialEq)]
pub struct Waterline {
    /// `climb`: the part on the right of the travel; `conventional`: on the left.
    pub direction: CutDirection,
    /// A level at every horizontal upward face of the part (plus `allowance_z`), besides the
    /// evenly spaced ones.
    pub flat_levels: bool,
    /// Cut only where the cutter's contact lies on a facet with its slope in this range (D53,
    /// D160, [`crate::slope`]): a loop is kept where its vertices' contacts do, as open pieces
    /// where it leaves them; `None`: every loop whole.
    pub slope: Option<Slope>,
    /// The order of the loops (M2h.14): level by level, or stack by stack ([`region_order`]).
    pub order: WaterlineOrder,
    /// The distance between levels along the surface (mm, M2m.9): the levels lie closer over
    /// shallow finished faces ([`spacing`]); `None`: evenly spread.
    pub stepover: Option<f64>,
}

impl Default for Waterline {
    fn default() -> Self {
        Waterline {
            direction: CutDirection::default(),
            flat_levels: true,
            slope: None,
            order: WaterlineOrder::default(),
            stepover: None,
        }
    }
}

impl Waterline {
    /// The parameters of a job's `waterline` operation.
    pub fn of(w: &pathcraft_job::Waterline) -> Waterline {
        Waterline {
            direction: w.direction,
            flat_levels: w.flat_levels,
            slope: w.slope,
            order: w.order,
            stepover: w.stepover,
        }
    }
}

/// The supported shape with radius `radius` and corner radius `corner` (0 flat, `radius` ball).
fn shape(radius: f64, corner: f64) -> Cutter {
    if corner <= 0.0 {
        Cutter::Flat { d: 2.0 * radius }
    } else if corner >= radius {
        Cutter::Ball { d: 2.0 * radius }
    } else {
        Cutter::Bull {
            d: 2.0 * radius,
            r: corner,
        }
    }
}

fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}

/// The distance in the plane from `p` to the rectangle `min..max` (0 inside).
fn rect_dist(p: Vec2, min: Vec2, max: Vec2) -> f64 {
    let dx = (min.x - p.x).max(p.x - max.x).max(0.0);
    let dy = (min.y - p.y).max(p.y - max.y).max(0.0);
    Vec2::new(dx, dy).length()
}

/// A feature the net is too coarse to see: where, at which level, how high above it.
#[derive(Debug, Clone, Copy)]
struct Missed {
    at: Vec2,
    z: f64,
    rise: f64,
}

/// A loop, or an open piece of one (false), as tool-centre points.
type Piece = (Vec<Vec2>, bool);

/// One level's loops before they are ordered: each kept loop's point count (for the budget) and
/// its pieces, then the error that stopped the level, if any; the material the net misses; and
/// the space between the net's nodes (`narrow`): room for the tool that got no loop, where the
/// search for such room stopped, and the pieces no tool position reaches (with their areas); and
/// the moves that stay inside the level's boundary (`tighten`).
#[derive(Default)]
struct LevelLoops {
    rings: Vec<(usize, Vec<Piece>)>,
    failed: Option<StrategyError>,
    worst: Option<Missed>,
    untraced: Vec<Vec2>,
    stopped: Option<Vec2>,
    unreached: Vec<(Vec2, f64)>,
    slack: Vec<Slack>,
    /// The selected faces the kept loops come within the band of (M2h.12).
    touched: BTreeSet<u32>,
}

/// A place on a level a diagnostic is about, with a size (an area, or 0).
#[derive(Debug, Clone, Copy)]
struct Spot {
    at: Vec2,
    z: f64,
    size: f64,
}

/// Plans waterline finishing of `part` (a closed mesh in the workpiece frame, like
/// `Context::planar`) inside the stock of `ctx`.
///
/// Heights: `top` (default: the part's top, at most the stock top; the first level lies one
/// step below it), `bottom` (default: the part's lowest point, at least the stock bottom;
/// below the stock bottom is an error), `step_down` (default a quarter of the effective
/// diameter), `allowance_xy` and `allowance_z` (default 0). Levels are spread evenly from `top`
/// to `bottom`, the last on `bottom`; with `flat_levels` every horizontal upward face between
/// them adds a level at its height plus `allowance_z` (and `Z_MARGIN`), so its floor keeps
/// exactly the allowance. Levels at or above the stock top cut nothing and are left out. Every
/// level's loops run nearest first, top level first.
pub fn plan(w: &Waterline, ctx: &Context, part: &Mesh) -> Result<Plan, StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let geo_at = format!("{op}/geometry/part");
    let drop_err = |e: DropError| StrategyError::new(e.code(), geo_at.clone(), e.to_string());
    let tool = &ctx.tool;
    let real = tool.effective_cutter();
    let d = tool.effective_diameter();
    let radius = d / 2.0;
    let mut diagnostics = Vec::new();

    let h = ctx.heights;
    let allowance = |v: Option<f64>, field: &str| -> Result<f64, StrategyError> {
        let a = v.unwrap_or(0.0);
        if a.is_finite() && a >= 0.0 {
            Ok(a)
        } else {
            Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/heights/{field}"),
                format!("{a} is not a finite allowance of at least 0"),
            ))
        }
    };
    let a_xy = allowance(h.allowance_xy, "allowance_xy")?;
    let a_z = allowance(h.allowance_z, "allowance_z")?;

    // A `faces` selection limits the loops to the faces (M2h.12, `faces`); the other kinds
    // name 2D geometry a waterline does not read.
    let select_at = format!("{op}/geometry/select/faces");
    let selected = match &ctx.select {
        Selection::All => None,
        Selection::Faces(entries) => Some(faces::Selected::new(
            part,
            ctx.faces.as_ref(),
            entries,
            &select_at,
        )?),
        Selection::Edges(_) | Selection::Curves(_) | Selection::Regions(_) => {
            let kind = match &ctx.select {
                Selection::Edges(_) => "edges",
                Selection::Curves(_) => "curves",
                _ => "regions",
            };
            return Err(StrategyError::new(
                code::UNSUPPORTED,
                format!("{op}/geometry/select/{kind}"),
                "waterline finishes the whole part (`all`) or its selected faces (`faces`); \
                 selecting other parts of it is not implemented"
                    .to_owned(),
            ));
        }
    };
    if part.triangle_count() == part.degenerate_count() {
        return err(
            code::INVALID_VALUE,
            "/geometry/part",
            "the part's mesh has no triangle with area".to_owned(),
        );
    }
    slice::check_closed(part)
        .map_err(|e| StrategyError::new(code::INVALID_VALUE, geo_at.clone(), e.to_string()))?;

    let stock = ctx.stock;
    let stock_top = stock.max.z;
    let bbox = part.bbox();
    let top = h.top.unwrap_or(bbox.max.z.min(stock_top));
    if !top.is_finite() {
        return err(
            code::INVALID_VALUE,
            "/heights/top",
            format!("{top} is not a finite height"),
        );
    }
    // A faces waterline ends at the faces' lowest point (M2m.9): a level below them cuts
    // nothing on them, only the stock beside the part.
    let lowest = selected.as_ref().map_or(bbox.min.z, |s| s.lowest());
    let bottom = h.bottom.unwrap_or(lowest.max(stock.min.z));
    // Faces that lie wholly at or above the top (a top face): no level reaches them, and the
    // default bottom is no bottom below it.
    if h.bottom.is_none() && selected.is_some() && bottom >= top {
        return err(
            code::NOTHING_TO_CUT,
            "/geometry/select/faces",
            format!(
                "the selected faces lie at or above the waterline's top (z = {}), whose first \
                 level lies a step below it: no loop reaches them",
                num(top)
            ),
        );
    }
    if !bottom.is_finite() || bottom < stock.min.z {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} is below the stock bottom {}", stock.min.z),
        );
    }
    if bottom >= top {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} is not below the top {top}"),
        );
    }
    let step = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
    if !(step.is_finite() && step > 0.0) {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!("{step} is not a positive step"),
        );
    }
    if step > tool.flute_length {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!(
                "{step} mm is more than the flute length {} mm",
                tool.flute_length
            ),
        );
    }
    let depth = stock_top - bottom;
    if depth > tool.stickout {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!(
                "the waterline reaches {} mm into the stock, more than the tool's stickout {} \
                 mm: the holder would reach the stock",
                num(depth),
                tool.stickout
            ),
        );
    }
    if depth > tool.flute_length && tool.shank_d > d {
        return Err(StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/tool"),
            format!(
                "the waterline reaches {} mm into the stock, more than the flute length {} mm, \
                 and the shank ({} mm) is wider than the cut ({d} mm): the shank would rub the \
                 material above",
                num(depth),
                tool.flute_length,
                tool.shank_d
            ),
        ));
    }

    // The cutters (module note): base, check, vertex, and the check cutter for arcs.
    let m_ball = a_xy.min(a_z);
    let base_r = radius + a_xy;
    // The cutters below are end mills of the real one's corner radius: a cone kind has none,
    // and is refused rather than taken for a flat end mill.
    let corner = real.corner_radius().ok_or_else(|| {
        StrategyError::new(
            code::UNSUPPORTED,
            format!("{op}/tool"),
            format!(
                "waterline models flat, ball and bull-nose end mills, not a cutter of kind `{}` \
                 ({})",
                real.kind(),
                real.kind_name()
            ),
        )
    })? + m_ball;
    let margin = WALL_MARGIN;
    let base_c = shape(base_r, corner);
    let check_c = shape(base_r + margin, corner);
    let vertex_c = shape(base_r + 2.0 * margin, corner);
    let arc_c = shape(base_r + margin + refine::ARC_SAG, corner);
    let drop_by = a_z + Z_MARGIN;
    // A faces waterline's default bottom is the faces' lowest point (M2m.9), so that no level
    // cuts the stock beside the part below them (`part_not_held` at the tabs' top). A cutter
    // with a corner touches a facet of slope θ only corner · (1 − cos θ) above its tip: the
    // faces' foot keeps a fillet up to that high, which is said, never left silently. On the
    // stock bottom no lower bottom could finish it (as for every waterline there before M2m.9).
    if h.bottom.is_none()
        && bottom > stock.min.z
        && let Some(sel) = &selected
        && let Some((at, rise)) = foot_left(sel, bottom, corner)
        && rise > Z_MARGIN
    {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code::UNREACHABLE,
            pointer: format!("{op}/heights/bottom"),
            message: format!(
                "the selected faces' foot near ({}, {}, {}) keeps up to {} mm of material: the \
                 cutter's corner reaches it only with its tip that much below the faces' lowest \
                 point, where the waterline stops by default so as not to cut the stock beside \
                 the part below them; set `bottom` lower to finish it",
                num(at.x),
                num(at.y),
                num(bottom),
                num(rise)
            ),
            at: Some(Vec3::new(at.x, at.y, bottom)),
        });
    }
    let even = match w.stepover {
        None => even(top, bottom, step)?,
        Some(s) => {
            if !(s.is_finite() && s > 0.0) {
                return err(
                    code::INVALID_VALUE,
                    "/kind/waterline/stepover",
                    format!("{s} is not a stepover above 0 mm"),
                );
            }
            // The finished surface: the selected faces, or the whole part, within the slope
            // range; never a triangle turned down, which a tool along +Z does not touch.
            let in_range = w.slope.as_ref().map(crate::slope::facet_filter);
            let in_range = |t: &[Vec3; 3]| in_range.as_ref().is_none_or(|f| f(t));
            let facets: Vec<[Vec3; 3]> = match &selected {
                Some(sel) => sel.touchable().filter(in_range).collect(),
                None => part
                    .iter_triangles()
                    .filter(|t| !faces::faces_down(t) && in_range(t))
                    .collect(),
            };
            spacing::levels(
                facets.into_iter(),
                top,
                bottom,
                step,
                s,
                &format!("{op}/kind/waterline/stepover"),
            )?
        }
    };
    let levels = levels(part, &even, top, bottom, drop_by, w.flat_levels)?;

    let bvh =
        Bvh::new(part).map_err(|e| StrategyError::new(e.code(), geo_at.clone(), e.to_string()))?;
    let new = |c: &Cutter| {
        crate::dropcutter::drop_along_z(&bvh, c, axis)
            .map_err(|e| StrategyError::new(e.code(), format!("{op}/tool"), e.to_string()))
    };
    let (base, vertex, check, arc) = (new(&base_c)?, new(&vertex_c)?, new(&check_c)?, new(&arc_c)?);
    let needle = new(&shape(0.5 * narrow::NEEDLE_D, 0.0))?;
    // A slope range keeps the loop vertices whose contact lies on a facet in it (D160,
    // `crate::slope`): the vertex cutter's drop where it lands on the level, else (beside a
    // vertical wall) the test of a face selection with those facets as one face.
    let slope_at = format!("{op}/kind/waterline/slope");
    let region = match &w.slope {
        Some(s) => {
            let range = SlopeRange::new(part, s, &slope_at)?;
            Some((
                ContactMask::new(part, range.labels()),
                faces::Selected::new(part, Some(range.labels()), &[0], &slope_at)?,
                // A contact on the range's border is kept over air alone (D166).
                crate::dropcutter::body::material(ctx, axis, vertex_c.diameter() / 2.0)?,
            ))
        }
        None => None,
    };
    // The selected faces' test (M2h.12, `faces`): the vertex cutter grown by the band.
    let band = faces::band(step, radius);
    // Faces all turned down: no loop can reach them, each is said, and nothing is cut.
    if let Some(sel) = selected.as_ref().filter(|s| s.untouchable()) {
        let reach = faces::Reach {
            top,
            bottom,
            d: band,
            r: base_r + 2.0 * margin,
            corner,
            axis,
            stock: (stock.min.xy(), stock.max.xy()),
            radius,
            kept: &[],
            at: &select_at,
        };
        let mut notes = Vec::new();
        faces::unreached(
            sel,
            &BTreeSet::new(),
            &reach,
            &|| ctx.checkpoint(),
            &mut notes,
        )?;
        let why: Vec<&str> = notes.iter().map(|d| d.message.as_str()).collect();
        return err(
            code::NOTHING_TO_CUT,
            "/geometry/select/faces",
            format!("no selected face can get a loop: {}", why.join("; ")),
        );
    }
    // The net over the stock, wide enough that every loop around material the tool can reach
    // lies inside it.
    let (smin, smax) = (stock.min.xy(), stock.max.xy());
    let mut spacing = (radius * NET_FRACTION).clamp(NET_MIN, NET_MAX);
    let wanted = spacing;
    let (nx, ny, origin) = loop {
        let pad = base_r + 2.0 * margin + 2.0 * spacing;
        let size = smax - smin + Vec2::new(2.0 * pad, 2.0 * pad);
        let nx = (size.x / spacing).ceil();
        let ny = (size.y / spacing).ceil();
        let nodes = (nx + 1.0) * (ny + 1.0);
        if !nodes.is_finite() {
            return err(
                code::TOO_LARGE,
                "/geometry/part",
                "the stock is too large for a net".to_owned(),
            );
        }
        if nodes <= MAX_NET_NODES as f64 {
            break (nx as usize, ny as usize, smin - Vec2::new(pad, pad));
        }
        spacing *= (nodes / MAX_NET_NODES as f64).sqrt() * 1.01;
    };
    if spacing > wanted {
        diagnostics.push(Diagnostic {
            severity: Severity::Info,
            code: code::SMALL_FEATURE,
            pointer: format!("{op}/geometry"),
            message: format!(
                "the stock is large for the tool: the waterline's net has a spacing of {} mm \
                 instead of {} mm, so features of the part that rise less above a level than \
                 the cutter's profile at that distance may get no loop there",
                num(spacing),
                num(wanted)
            ),
            at: None,
        });
    }
    let (net, drops) = Net::new(&base, origin, spacing, nx, ny).map_err(drop_err)?;
    // What finds the space between the net's nodes (`narrow`).
    let seen = narrow::Shape {
        r: base_r,
        c: corner,
        g: 2.0 * margin,
    };
    let sight = narrow::Sight::new(&net, &drops, &needle, part, &seen).map_err(drop_err)?;
    drop(drops);
    let finder = Finder {
        net: &net,
        sight,
        needle,
        part,
        bvh: &bvh,
        shape: seen,
    };
    // Space is out of the tool's reach beyond the far corner of a square the vertex cutter just
    // fits, plus what the net's free nodes leave unseen of the free space around them.
    let reach = std::f64::consts::SQRT_2 * (base_r + 2.0 * margin) + spacing;
    let probe = Probe {
        cut: Cutters {
            base,
            vertex,
            gap: 2.0 * margin,
            reach: 4.0 * spacing,
        },
        check,
        arc,
        bvh: &bvh,
        w: margin,
        cancel: &ctx.cancel,
        stock: (smin, smax),
        radius,
    };
    let unresolved = |z: f64, at: Vec2| {
        StrategyError::new(
            code::UNSUPPORTED,
            geo_at.clone(),
            format!(
                "the waterline at z = {} cannot be kept off the part near ({}, {}): a feature \
                 there is finer than the margin of {margin} mm",
                num(z),
                num(at.x),
                num(at.y)
            ),
        )
    };
    let place_err = |z: f64| {
        move |e: PlaceError| match e {
            PlaceError::Drop(e) => drop_err(e),
            PlaceError::Unresolved { at } => unresolved(z, at),
            PlaceError::Cancelled => crate::cancelled(op),
        }
    };

    let (side, reverse) = match w.direction {
        CutDirection::Climb => (Side::Left, true),
        CutDirection::Conventional => (Side::Right, false),
    };
    // Each level's loops, made safe, and the material the net misses there, on several cores
    // (`crate::par`): they read only the net, filled above. What accumulates across levels (the
    // point budget, the order of the loops, the chains) is taken in level order below.
    let level_work = |&(z, limit): &(f64, f64)| -> Result<Option<LevelLoops>, StrategyError> {
        if z >= stock_top {
            return Ok(None);
        }
        ctx.checkpoint()?;
        let found = net
            .contours(&probe.cut, limit, &ctx.cancel)
            .map_err(place_err(z))?;
        let mut out = LevelLoops::default();
        // The selected surface up to the band above the level, and the test over it (M2h.12,
        // `faces`).
        let surface = match &selected {
            Some(s) => Some(s.below(limit + band, &select_at)?),
            None => None,
        };
        let touch = match &surface {
            Some(b) => Some(
                faces::Touch::new(b, base_r + 2.0 * margin, corner, band, axis)
                    .map_err(drop_err)?,
            ),
            None => None,
        };
        // Where a loop is kept (`pieces`): in the slope region and on the selected faces. A
        // loop vertex on a face counts the face as reached (`faces::unreached`); the space
        // between the nodes is searched where the tool would be on the faces, without counting.
        let tally = faces::Tally::new(touch.as_ref(), limit);
        let on_faces = |p: Vec2, count: bool| tally.on_faces(p, count);
        // The slope range's facets (`crate::slope`): the vertex cutter's contact where its drop
        // lands on the level (within the band), else the band's test, as for faces.
        let in_range_surface = match &region {
            Some((_, r, _)) => Some(r.below(limit + band, &slope_at)?),
            None => None,
        };
        let in_range_touch = match &in_range_surface {
            Some(b) => Some(
                faces::Touch::new(b, base_r + 2.0 * margin, corner, band, axis)
                    .map_err(drop_err)?,
            ),
            None => None,
        };
        let slope_tally = faces::Tally::new(in_range_touch.as_ref(), limit);
        let slope_failed: std::cell::RefCell<Option<DropError>> = std::cell::RefCell::new(None);
        let in_slope = |p: Vec2| {
            let Some((mask, _, material)) = &region else {
                return true;
            };
            match vertex.drop_at(Vec3::new(p.x, p.y, 0.0)) {
                // On the level: a contact out of the range is kept within the band of a facet
                // in it, as two ranges share their border (`crate::slope`), unless it lies on
                // the range's border, where the cutter rolls off a facet in it.
                Ok(Some(c)) if (c.tip.z - limit).abs() <= band => {
                    if mask.keeps(&c) {
                        true
                    } else if mask.on_border(&c) {
                        !mask
                            .over_air(&c, p, vertex_c.diameter() / 2.0, c.tip.z, material)
                            .is_empty()
                    } else {
                        slope_tally.on_faces(p, false)
                    }
                }
                Ok(_) => slope_tally.on_faces(p, false),
                Err(e) => {
                    slope_failed.borrow_mut().get_or_insert(e);
                    true
                }
            }
        };
        // With `count`, a kept loop's vertex: it counts its face as reached.
        let keep = |p: Vec2, count: bool| in_slope(p) && on_faces(p, count);
        // The cells of the net the loops pass through.
        let mut looped: BTreeSet<(usize, usize)> = BTreeSet::new();
        for ring in found {
            if let Err(e) = ctx.checkpoint() {
                out.failed = Some(e);
                return Ok(Some(out));
            }
            let tight = probe
                .refine(&ring, limit)
                .and_then(|r| probe.tighten(&r, limit, Around::default()));
            let (mut ring, slack) = match tight {
                Ok(r) => r,
                Err(e) => {
                    out.failed = Some(place_err(z)(e));
                    return Ok(Some(out));
                }
            };
            out.slack
                .extend(slack.into_iter().filter(|s| keep(s.at, false)));
            for (k, &a) in ring.iter().enumerate() {
                let b = ring.get((k + 1) % ring.len()).copied().unwrap_or(a);
                let steps = ((b - a).length() / (0.5 * spacing)).ceil().clamp(1.0, 1e6) as usize;
                looped.extend(
                    (0..steps).filter_map(|i| net.cell_of(a + (b - a) * (i as f64 / steps as f64))),
                );
            }
            // Loops whose tool never overlaps the stock cut air.
            if !ring.iter().any(|&p| rect_dist(p, smin, smax) < radius) {
                continue;
            }
            let points = ring.len();
            if reverse {
                ring.reverse();
            }
            // Closed loops, and open pieces of loops where they leave the slope region or the
            // selected faces.
            let kept = if region.is_none() && selected.is_none() {
                vec![(ring, true)]
            } else {
                let inside: Vec<bool> = ring.iter().map(|&p| keep(p, true)).collect();
                pieces(&ring, &inside)
            };
            out.rings.push((points, kept));
        }
        // The space between the net's nodes: room for the tool there gets loops from a finer
        // net of its own, or is reported; so is the space no tool position reaches.
        let in_region = |p: Vec2| in_slope(p) && on_faces(p, false);
        let near_stock = |p: Vec2| rect_dist(p, smin, smax) < radius && in_region(p);
        let rooms = finder
            .rooms(&probe.cut, limit, &looped, &near_stock, &ctx.cancel)
            .map_err(place_err(z))?;
        out.stopped = rooms.stopped;
        let mut fine_drops = narrow::MAX_PATCH_DROPS;
        for group in narrow::groups(&rooms.rooms) {
            let fine = Fine {
                finder: &finder,
                probe: &probe,
                limit,
                reverse,
                keep: &keep,
                stock: (smin, smax),
                radius,
            };
            let (rings, untraced, slack) =
                fine.loops(&group, &mut fine_drops).map_err(place_err(z))?;
            out.rings.extend(rings);
            out.slack.extend(slack);
            out.untraced.extend(untraced.iter().map(|r| r.at));
        }
        let in_stock = |p: Vec2| rect_dist(p, smin, smax) <= 0.0 && in_region(p);
        out.unreached = finder
            .unreached(limit, &rooms.rooms, reach, &in_stock, &ctx.cancel)
            .map_err(place_err(z))?;
        // Material the net is too coarse to see: a part corner above the limit (its own cutter
        // location is above it) in a cell whose corners are all free.
        for v in part.vertices() {
            if v.z <= limit {
                continue;
            }
            let Some((i, j)) = net.cell_of(v.xy()) else {
                continue;
            };
            if !net.cell_free(i, j, limit) || rect_dist(v.xy(), smin, smax) >= radius {
                continue;
            }
            let rise = v.z - limit;
            if out.worst.is_none_or(|m| rise > m.rise) {
                out.worst = Some(Missed {
                    at: v.xy(),
                    z,
                    rise,
                });
            }
        }
        let (touched, failed) = tally.finish();
        if let Some(e) = failed
            .or(slope_tally.finish().1)
            .or(slope_failed.into_inner())
        {
            out.failed = Some(drop_err(e));
        }
        out.touched = touched;
        Ok(Some(out))
    };
    let done = crate::par::map_until(&levels, level_work, |r| match r {
        Ok(Some(l)) => l.failed.is_some(),
        Ok(None) => false,
        Err(_) => true,
    });

    // A cancel ends the plan where it was met; nothing after it checks the token again.
    if let Some(e) = done.iter().flatten().find_map(|r| match r {
        Err(e)
        | Ok(Some(LevelLoops {
            failed: Some(e), ..
        })) if e.code == code::CANCELLED => Some(e.clone()),
        _ => None,
    }) {
        return Err(e);
    }

    let mut chains: Vec<Chain> = Vec::new();
    // Each chain's level: its index in `levels`, its height and the check cutter's limit there.
    let mut chain_levels: Vec<(usize, f64, f64)> = Vec::new();
    let mut missed: Vec<Missed> = Vec::new();
    let (mut untraced, mut stopped, mut unreached) = (Vec::new(), Vec::new(), Vec::new());
    let mut slack: Vec<Spot> = Vec::new();
    // The selected faces reached, and every kept vertex with its limit (M2h.12).
    let mut touched: BTreeSet<u32> = BTreeSet::new();
    let mut kept: Vec<(Vec2, f64)> = Vec::new();
    let mut at: Option<Vec2> = None;
    let mut budget = MAX_POINTS;
    // Each level's loops (index in `levels`, height, limit, pieces), in level order.
    let mut per_level: Vec<(usize, f64, f64, Vec<Piece>)> = Vec::new();
    for (li, (level, done)) in levels.iter().zip(done).enumerate() {
        let (z, limit) = *level;
        let found = match done {
            Some(r) => r?,
            None => level_work(level)?,
        };
        let Some(found) = found else {
            continue;
        };
        let mut loops: Vec<(Vec<Vec2>, bool)> = Vec::new();
        for (points, kept) in found.rings {
            budget = budget.checked_sub(points + 1).ok_or_else(|| {
                StrategyError::new(
                    code::TOO_LARGE,
                    geo_at.clone(),
                    format!("the loops have more than {MAX_POINTS} points"),
                )
            })?;
            loops.extend(kept);
        }
        if let Some(e) = found.failed {
            return Err(e);
        }
        if selected.is_some() {
            touched.extend(found.touched.iter().copied());
            kept.extend(loops.iter().flat_map(|l| l.0.iter().map(|&p| (p, limit))));
        }
        missed.extend(found.worst);
        let spot = |at: Vec2, size: f64| Spot { at, z, size };
        untraced.extend(found.untraced.iter().map(|&p| spot(p, 0.0)));
        stopped.extend(found.stopped.map(|p| spot(p, 0.0)));
        slack.extend(found.slack.iter().map(|s| spot(s.at, s.by)));
        unreached.extend(
            found
                .unreached
                .iter()
                .filter(|u| u.1 >= crate::rest::MIN_AREA)
                .map(|&(p, area)| spot(p, area)),
        );

        per_level.push((li, z, limit, loops));
    }

    // The order of the loops: level by level (the default), or stack by stack (M2h.14). Either
    // way each is entered at its vertex nearest to where the one before it ended.
    ctx.checkpoint()?;
    let order: Vec<(usize, usize)> = match w.order {
        WaterlineOrder::Level => level_order(&per_level),
        WaterlineOrder::Region => region_order(&per_level, &|| ctx.checkpoint())?,
    };
    let mut taken: Vec<Vec<Option<Piece>>> = per_level
        .iter_mut()
        .map(|l| std::mem::take(&mut l.3).into_iter().map(Some).collect())
        .collect();
    for (k, i) in order {
        let Some((li, z, limit, _)) = per_level.get(k) else {
            continue;
        };
        let (li, z, limit) = (*li, *z, *limit);
        let Some((mut ring, closed)) = taken
            .get_mut(k)
            .and_then(|l| l.get_mut(i))
            .and_then(Option::take)
        else {
            continue;
        };
        if closed && let Some(p) = at {
            let k = ring
                .iter()
                .enumerate()
                .map(|(i, &q)| (i, (q - p).length()))
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map_or(0, |(i, _)| i);
            ring.rotate_left(k);
        }
        let (Some(&start), Some(&end)) = (ring.first(), ring.last()) else {
            continue;
        };
        at = Some(if closed { start } else { end });
        chains.push(
            chain(
                &probe, &ring, closed, z, limit, li, side, ctx, smin, smax, radius,
            )
            .map_err(drop_err)?,
        );
        chain_levels.push((li, z, limit));
    }

    diagnostics.extend(report(&missed, radius, spacing, &format!("{op}/geometry")));
    let warn = |spots: &[Spot],
                one: &dyn Fn(Vec2, &str, f64) -> String,
                more: &dyn Fn(usize) -> String| {
        noted(spots, radius, &format!("{op}/geometry"), one, more)
    };
    diagnostics.extend(warn(
        &unreached,
        &|at, levels, area| {
            format!(
                "material near ({}, {}) {levels} is narrower than the tool and left uncut (up \
                 to {} mm² per level)",
                num(at.x),
                num(at.y),
                num(area)
            )
        },
        &|n| format!("{n} more places with material narrower than the tool are left uncut"),
    ));
    diagnostics.extend(slack_warnings(&slack, radius, &format!("{op}/geometry")));
    diagnostics.extend(warn(
        &untraced,
        &|at, levels, _| {
            format!(
                "the tool fits the space near ({}, {}) {levels}, which is narrower than the \
                 waterline's net spacing ({} mm), but no loop could be traced there: it is left \
                 uncut",
                num(at.x),
                num(at.y),
                num(spacing)
            )
        },
        &|n| format!("{n} more places the tool fits get no loop and are left uncut"),
    ));
    diagnostics.extend(warn(
        &stopped,
        &|at, levels, _| {
            format!(
                "the search for space narrower than the waterline's net spacing ({} mm) stopped \
                 near ({}, {}) {levels} after {} drops: space the tool fits may be left uncut \
                 from there on",
                num(spacing),
                num(at.x),
                num(at.y),
                narrow::MAX_SEARCH_DROPS
            )
        },
        &|n| format!("at {n} more places the search for narrow space stopped"),
    ));
    // The selected faces no loop reaches, each said with why; none reached is nothing to cut.
    if let Some(sel) = &selected {
        let reach = faces::Reach {
            top,
            bottom,
            d: band,
            r: base_r + 2.0 * margin,
            corner,
            axis,
            stock: (smin, smax),
            radius,
            kept: &kept,
            at: &select_at,
        };
        if faces::unreached(
            sel,
            &touched,
            &reach,
            &|| ctx.checkpoint(),
            &mut diagnostics,
        )? {
            return err(
                code::NOTHING_TO_CUT,
                "/geometry/select/faces",
                format!(
                    "no level has a loop within {} mm of a selected face where the tool meets \
                     the stock",
                    num(band)
                ),
            );
        }
    }
    if chains.is_empty() {
        let finer = match missed.first() {
            Some(m) => format!(
                "; the part rises above a level over less than the net spacing ({} mm) near \
                 ({}, {}) at z = {}",
                num(spacing),
                num(m.at.x),
                num(m.at.y),
                num(m.z)
            ),
            None => String::new(),
        };
        if let Some(s) = &w.slope {
            let (lo, hi) = s.range();
            return err(
                code::NOTHING_TO_CUT,
                "/kind/waterline/slope",
                format!(
                    "no level has a loop where the tool meets the stock and the part's slope \
                     lies from {lo}° to {hi}°{finer}"
                ),
            );
        }
        return err(
            code::NOTHING_TO_CUT,
            "/geometry",
            format!("no level has a loop where the tool meets the stock{finer}"),
        );
    }
    let links = if ctx.keep_down {
        ctx.checkpoint()?;
        use crate::dropcutter::links::Withheld;
        let (offered, notes) =
            crate::dropcutter::links::offer_for(ctx, &bvh, part, a_xy, a_z, bottom, &chains)?;
        diagnostics.extend(notes);
        let mut withheld = offered.withheld;
        // A link joins one level to the same or the next one only: where a slope limit leaves
        // levels out between two loops, a surface link would descend by several steps.
        let mut links = Vec::new();
        for l in offered.links {
            if adjacent(&chain_levels, l.after) {
                links.push(l);
            } else {
                withheld.push((l.after, Withheld::Levels));
            }
        }
        for after in 0..chains.len().saturating_sub(1) {
            if !adjacent(&chain_levels, after) && !withheld.iter().any(|w| w.0 == after) {
                withheld.push((after, Withheld::Levels));
            }
        }
        links.extend(level_links(&chains, &chain_levels, &links, &probe, d).map_err(drop_err)?);
        links.sort_by_key(|l| l.after);
        diagnostics.extend(crate::dropcutter::links::withheld_note(
            op, &withheld, &links,
        ));
        links
    } else {
        Vec::new()
    };
    Ok(Plan {
        toolpath: Toolpath {
            axis,
            chains,
            reorder: false,
            links,
        },
        diagnostics,
    })
}

/// How far the tool travels from `at` into `piece`: to a closed loop's nearest vertex, to an open
/// piece's start (0 with no `at`).
fn entry_dist(piece: &Piece, at: Option<Vec2>) -> f64 {
    let (ring, closed) = piece;
    at.map_or(0.0, |p| {
        let pts = if *closed {
            ring.as_slice()
        } else {
            ring.get(..1).unwrap_or(&[])
        };
        pts.iter()
            .map(|&q| (q - p).length())
            .fold(f64::INFINITY, f64::min)
    })
}

/// Where the tool leaves `piece` entered from `at`: a closed loop where it was entered (its vertex
/// nearest to `at`, the first such; its first without `at`), an open piece at its end. `None`
/// for an empty piece.
fn leaves(piece: &Piece, at: Option<Vec2>) -> Option<Vec2> {
    let (ring, closed) = piece;
    if !*closed {
        return ring.last().copied();
    }
    let p = match at {
        Some(p) => p,
        None => return ring.first().copied(),
    };
    ring.iter()
        .enumerate()
        .map(|(i, &q)| (i, (q - p).length()))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .and_then(|(i, _)| ring.get(i).copied())
}

/// Level by level, top first; each level's pieces nearest first from where the one before
/// ended (ties by index). By (position in `levels`, index among its pieces).
fn level_order(levels: &[(usize, f64, f64, Vec<Piece>)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at: Option<Vec2> = None;
    for (k, level) in levels.iter().enumerate() {
        let pieces = &level.3;
        let mut left: Vec<usize> = (0..pieces.len()).collect();
        while !left.is_empty() {
            let pick = left
                .iter()
                .enumerate()
                .map(|(pos, &i)| {
                    (
                        pos,
                        pieces.get(i).map_or(f64::INFINITY, |p| entry_dist(p, at)),
                    )
                })
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map_or(0, |(pos, _)| pos);
            let i = left.remove(pick.min(left.len() - 1));
            if let Some(next) = pieces.get(i).and_then(|p| leaves(p, at)) {
                at = Some(next);
            }
            out.push((k, i));
        }
    }
    out
}

/// The signed area of a closed ring (positive counter-clockwise).
fn signed_area(ring: &[Vec2]) -> f64 {
    let n = ring.len();
    (0..n)
        .filter_map(|k| {
            let (a, b) = (ring.get(k)?, ring.get((k + 1) % n)?);
            Some(a.x * b.y - b.x * a.y)
        })
        .sum::<f64>()
        / 2.0
}

/// Stack by stack (M2h.14): a closed loop's parents are the closed loops of the level above that
/// run the same way round (both around material, or both inside a hollow) and that it lies in or
/// that lie in it, a stack of loops nested level to level; an open piece's (a slope limit's) are
/// all the pieces of the level above, so open pieces keep level first. A piece is ready once its
/// parents are cut. After each piece the nearest ready piece below it in its stack (one whose
/// parents include it) comes next, so a stack is cut down to its bottom; when there is none, the
/// nearest ready piece of the highest level left starts the next stack. Ties by index; each
/// closed loop entered at its vertex nearest to where the one before ended.
fn region_order(
    levels: &[(usize, f64, f64, Vec<Piece>)],
    checkpoint: &dyn Fn() -> Result<(), StrategyError>,
) -> Result<Vec<(usize, usize)>, StrategyError> {
    type Node = (usize, usize);
    let bbox = |ring: &[Vec2]| {
        ring.iter().fold(
            (
                Vec2::new(f64::INFINITY, f64::INFINITY),
                Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
            ),
            |(lo, hi), p| {
                (
                    Vec2::new(lo.x.min(p.x), lo.y.min(p.y)),
                    Vec2::new(hi.x.max(p.x), hi.y.max(p.y)),
                )
            },
        )
    };
    let within = |a: (Vec2, Vec2), b: (Vec2, Vec2)| {
        a.0.x >= b.0.x && a.0.y >= b.0.y && a.1.x <= b.1.x && a.1.y <= b.1.y
    };
    let inside = |ring: &Vec<Vec2>, p: Vec2| slice::inside_even_odd(std::slice::from_ref(ring), p);
    // Each piece's box and orientation, once: the pairing below compares boxes only and runs
    // the point-in-polygon test where they nest.
    let shapes: Vec<Vec<((Vec2, Vec2), bool)>> = levels
        .iter()
        .map(|l| {
            l.3.iter()
                .map(|(ring, _)| (bbox(ring), signed_area(ring) > 0.0))
                .collect()
        })
        .collect();
    let shape = |k: usize, i: usize| shapes.get(k).and_then(|l| l.get(i)).copied();
    let mut parents: BTreeMap<Node, Vec<Node>> = BTreeMap::new();
    let mut children: BTreeMap<Node, Vec<Node>> = BTreeMap::new();
    for k in 1..levels.len() {
        checkpoint()?;
        let (Some(upper), Some(lower)) = (levels.get(k - 1), levels.get(k)) else {
            continue;
        };
        for (i, (ring, closed)) in lower.3.iter().enumerate() {
            let mut ps = Vec::new();
            for (j, (up, up_closed)) in upper.3.iter().enumerate() {
                let nested = if *closed && *up_closed {
                    let (Some((b, way)), Some((ub, up_way))) = (shape(k, i), shape(k - 1, j))
                    else {
                        continue;
                    };
                    way == up_way
                        && ((within(b, ub) && ring.first().is_some_and(|&p| inside(up, p)))
                            || (within(ub, b) && up.first().is_some_and(|&p| inside(ring, p))))
                } else {
                    // An open piece on either side: level first.
                    !*closed || !*up_closed
                };
                if nested {
                    ps.push((k - 1, j));
                }
            }
            for &p in &ps {
                children.entry(p).or_default().push((k, i));
            }
            parents.insert((k, i), ps);
        }
    }
    let mut waiting: BTreeMap<Node, usize> = parents.iter().map(|(n, ps)| (*n, ps.len())).collect();
    let mut ready: BTreeSet<Node> = BTreeSet::new();
    for (k, level) in levels.iter().enumerate() {
        for i in 0..level.3.len() {
            if waiting.get(&(k, i)).is_none_or(|w| *w == 0) {
                ready.insert((k, i));
            }
        }
    }
    let piece = |n: Node| levels.get(n.0).and_then(|l| l.3.get(n.1));
    let nearest = |cands: &mut dyn Iterator<Item = Node>, at: Option<Vec2>| {
        cands
            .map(|n| (n, piece(n).map_or(f64::INFINITY, |p| entry_dist(p, at))))
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map(|(n, _)| n)
    };
    let mut out = Vec::new();
    let mut at: Option<Vec2> = None;
    let mut last: Option<Node> = None;
    while !ready.is_empty() {
        // Each pick looks over the ready loops: a cancel is honoured between picks.
        if out.len() % 256 == 255 {
            checkpoint()?;
        }
        let below = last.and_then(|l| {
            let kids = children.get(&l)?;
            nearest(&mut kids.iter().copied().filter(|n| ready.contains(n)), at)
        });
        let next = below.or_else(|| {
            let top = ready.iter().next()?.0;
            nearest(&mut ready.iter().copied().filter(|n| n.0 == top), at)
        });
        let Some(n) = next else { break };
        ready.remove(&n);
        if let Some(next_at) = piece(n).and_then(|p| leaves(p, at)) {
            at = Some(next_at);
        }
        out.push(n);
        last = Some(n);
        for c in children.get(&n).into_iter().flatten() {
            if let Some(w) = waiting.get_mut(c) {
                *w = w.saturating_sub(1);
                if *w == 0 {
                    ready.insert(*c);
                }
            }
        }
    }
    Ok(out)
}

/// Loops (each with its point count and its pieces), the rooms that got none, and the moves
/// of the kept pieces that stay inside the level's boundary.
type Traced = (Vec<(usize, Vec<Piece>)>, Vec<Room>, Vec<Slack>);

/// What traces the room the net did not see on a finer net.
struct Fine<'a> {
    finder: &'a Finder<'a>,
    probe: &'a Probe<'a>,
    limit: f64,
    reverse: bool,
    /// Where a loop is kept: in the slope region and on the selected faces.
    /// With `true`, a kept loop's vertex, which counts its face as reached (`faces::Tally`);
    /// a slack move's place is tested with `false`.
    keep: &'a dyn Fn(Vec2, bool) -> bool,
    stock: (Vec2, Vec2),
    radius: f64,
}

impl Fine<'_> {
    /// The loops through the rooms of `group` (rooms whose cells touch), made safe like the
    /// net's own: traced on a finer net over the group's cells (`narrow::patch`) and kept where
    /// they run through those cells or the cells next to them (as open pieces where they
    /// leave them: the net's own loops go on from there); and the rooms that got no loop. The
    /// finer net's spacing is a quarter of the net's, and a quarter of that again while a room
    /// has no loop through or beside its cell, down to what the search resolves and while the
    /// finer net is not too large.
    fn loops(&self, group: &[Room], drops: &mut usize) -> Result<Traced, PlaceError> {
        let mut best = (Vec::new(), group.to_vec(), Vec::new());
        let mut hf = self.finder.net.h * narrow::PATCH_FRACTION;
        while hf >= 0.5 * narrow::STOP && !best.1.is_empty() {
            match self.traced(group, hf, drops)? {
                Some(traced) => best = traced,
                None => break,
            }
            hf *= narrow::PATCH_FRACTION;
        }
        Ok(best)
    }

    /// [`Fine::loops`] on a finer net of the spacing `hf`; `None` when that net would be too
    /// large or a loop of it cannot be kept off the part.
    fn traced(
        &self,
        group: &[Room],
        hf: f64,
        drops: &mut usize,
    ) -> Result<Option<Traced>, PlaceError> {
        let (net, cut) = (self.finder.net, &self.probe.cut);
        let Some(patch) = narrow::patch(net, &cut.base, group, hf, drops)? else {
            return Ok(None);
        };
        let found = match patch.net.contours(cut, self.limit, self.probe.cancel) {
            Ok(found) => found,
            Err(PlaceError::Unresolved { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let (mut rings, mut slacks) = (Vec::new(), Vec::new());
        let mut cut_cells: BTreeSet<(usize, usize)> = BTreeSet::new();
        // The finer net is real inside its mask and off its own border; beyond, its loops
        // follow no wall.
        let fine = &patch.net;
        let (lo, hi) = (
            fine.node(1, 1),
            fine.node(fine.nx.saturating_sub(1), fine.ny.saturating_sub(1)),
        );
        let live = |p: Vec2| {
            p.x > lo.x
                && p.y > lo.y
                && p.x < hi.x
                && p.y < hi.y
                && net.cell_of(p).is_some_and(|c| patch.mask.contains(&c))
        };
        let around = Around {
            border: Some((&live, fine.h)),
        };
        for ring in found {
            let tight = self
                .probe
                .refine(&ring, self.limit)
                .and_then(|r| self.probe.tighten(&r, self.limit, around));
            let (mut ring, slack) = match tight {
                Ok(r) => r,
                Err(PlaceError::Unresolved { .. }) => continue,
                Err(e) => return Err(e),
            };
            if !ring
                .iter()
                .any(|&p| rect_dist(p, self.stock.0, self.stock.1) < self.radius)
            {
                continue;
            }
            let points = ring.len();
            if self.reverse {
                ring.reverse();
            }
            let wanted = |p: Vec2| {
                net.cell_of(p).is_some_and(|c| patch.keep.contains(&c)) && (self.keep)(p, true)
            };
            let inside: Vec<bool> = ring.iter().map(|&p| wanted(p)).collect();
            let in_patch = |p: Vec2| net.cell_of(p).is_some_and(|c| patch.keep.contains(&c));
            slacks.extend(
                slack
                    .into_iter()
                    .filter(|s| in_patch(s.at) && (self.keep)(s.at, false)),
            );
            let kept = pieces(&ring, &inside);
            for (piece, _) in &kept {
                cut_cells.extend(piece.iter().filter_map(|&p| net.cell_of(p)));
            }
            if !kept.is_empty() {
                rings.push((points, kept));
            }
        }
        // A room has its loop when one passes through its cell or a cell next to it.
        let untraced = group
            .iter()
            .filter(|r| {
                !cut_cells
                    .iter()
                    .any(|c| c.0.abs_diff(r.cell.0) <= 1 && c.1.abs_diff(r.cell.1) <= 1)
            })
            .copied()
            .collect();
        Ok(Some((rings, untraced, slacks)))
    }
}

/// The pieces of the closed loop `ring` to keep where `inside` (one flag per vertex) says which
/// vertices lie in the slope region: the whole loop when all do, nothing when none does, else
/// every run of vertices inside, with the vertex before and the one after it (so the moves that
/// cross the region's edge are cut too), as open pieces in the loop's direction.
fn pieces(ring: &[Vec2], inside: &[bool]) -> Vec<(Vec<Vec2>, bool)> {
    let n = ring.len();
    if inside.iter().all(|&i| i) {
        return vec![(ring.to_vec(), true)];
    }
    // Start at a vertex outside, so that no run wraps around the end.
    let Some(first_out) = inside.iter().position(|&i| !i) else {
        return vec![];
    };
    let at = |k: usize| (first_out + k) % n;
    let flag = |k: usize| inside.get(at(k)).copied().unwrap_or(false);
    let point = |k: usize| ring.get(at(k)).copied();
    let mut out = Vec::new();
    let mut k = 0;
    while k < n {
        if !flag(k) {
            k += 1;
            continue;
        }
        let from = k;
        while k < n && flag(k) {
            k += 1;
        }
        // Vertices from - 1 (outside) to k (outside; vertex 0 again after the last run).
        let piece: Vec<Vec2> = (from - 1..=k).filter_map(point).collect();
        if piece.len() >= 2 {
            out.push((piece, false));
        }
    }
    out
}

/// Whether the chain `after` and the one after it lie on the same level or on consecutive
/// levels (`levels` holds each chain's level index, height and limit).
fn adjacent(levels: &[(usize, f64, f64)], after: usize) -> bool {
    match (levels.get(after), levels.get(after + 1)) {
        (Some(&(a, ..)), Some(&(b, ..))) => b == a || b == a + 1,
        _ => false,
    }
}

/// The links from one level down to the next where the drop-cutter surface gives none (beside
/// a near-vertical wall the surface just outside the lower loop lies below it, and a link along
/// it would reach below the level, `dropcutter::links`): across at the upper level to above the
/// next loop's start, the move certified clear of the part with the check cutter at the upper
/// level's limit as every loop move is (`refine`), then straight down onto it, one level down.
/// The next loop's start is a free cutter location, and one stays free when raised, so the move
/// down touches no part. `chains` with their levels (index, height, limit), the links already
/// offered and the tool's diameter (for the budget).
fn level_links(
    chains: &[Chain],
    levels: &[(usize, f64, f64)],
    offered: &[crate::Link],
    probe: &Probe,
    d: f64,
) -> Result<Vec<crate::Link>, DropError> {
    let budget = crate::keep_down_budget(d);
    let have: BTreeSet<usize> = offered.iter().map(|l| l.after).collect();
    let mut out = Vec::new();
    for (after, pair) in chains.windows(2).enumerate() {
        let [chain, next] = pair else { continue };
        let (Some(&(level, z, limit)), Some(&(next_level, below, _))) =
            (levels.get(after), levels.get(after + 1))
        else {
            continue;
        };
        if have.contains(&after) || next_level != level + 1 || below >= z {
            continue;
        }
        let exit = crate::dropcutter::links::exit_len(&chain.points);
        let from = chain
            .points
            .len()
            .checked_sub(1 + exit)
            .and_then(|k| chain.points.get(k));
        let (Some(&a), Some(&b)) = (from, next.points.first()) else {
            continue;
        };
        if a.z != z || b.z != below || (b.xy() - a.xy()).length() > budget {
            continue;
        }
        if a.xy() != b.xy() && probe.check.above_along(a.xy(), b.xy(), limit)?.is_some() {
            continue;
        }
        let mut points = Vec::with_capacity(2);
        if a.xy() != b.xy() {
            points.push(Vec3::new(b.x, b.y, z));
        }
        points.push(b);
        out.push(crate::Link {
            after,
            exit,
            points,
        });
    }
    Ok(out)
}

/// The chain of one closed loop at height `z` (or of an open piece of one, `closed` false),
/// ending with its exit: a feed straight up to the material top. The material a loop leaves beside and above it is not known here (what earlier
/// operations and levels left), and rapids must not touch any (the oracle sweeps a rapid with
/// the cylinder of the cutter's radius), so the tool leaves the material at feed along the
/// axis, which keeps it off the part (a cutter location stays free when raised). So the chain
/// ends on a move along the axis, and only a lead-in gets room (when the operation asks for
/// leads); a lead-out has none.
#[allow(clippy::too_many_arguments)]
fn chain(
    probe: &Probe,
    ring: &[Vec2],
    closed: bool,
    z: f64,
    limit: f64,
    group: usize,
    side: Side,
    ctx: &Context,
    smin: Vec2,
    smax: Vec2,
    radius: f64,
) -> Result<Chain, DropError> {
    let material_top = ctx.stock.max.z.max(z);
    let mut points: Vec<Vec3> = ring.iter().map(|p| Vec3::new(p.x, p.y, z)).collect();
    if let Some(&first) = points.first() {
        if closed {
            points.push(first);
        }
        if let Some(&last) = points.last()
            && material_top > z
        {
            points.push(Vec3::new(last.x, last.y, material_top));
        }
    }
    let start = ring.first().copied().unwrap_or(Vec2::ZERO);
    let (mut lead_room, mut line_room) = ([0.0, 0.0], [0.0, 0.0]);
    let first = ring.get(1).and_then(|&b| {
        let v = b - start;
        let l = v.length();
        (l > 0.0).then(|| v * (1.0 / l))
    });
    if ctx.wants_leads
        && let Some(u) = first
    {
        let left = u.perp();
        let nrm = if side == Side::Left { left } else { -left };
        lead_room[0] = probe.arc_room(start, u, nrm, false, limit)?;
        line_room[0] = probe.line_room(start, -u, limit)?;
    }
    Ok(Chain {
        points,
        bends: vec![],
        material_top,
        enters_material: rect_dist(start, smin, smax) < radius,
        dwell: None,
        group,
        entry_room: 0.0,
        waste: Some(side),
        lead_room,
        line_room,
        feed_scale: Vec::new(),
        power: Vec::new(),
    })
}

/// Where the selected faces' foot (their facets not horizontal that reach down to `bottom`) is
/// left the most by a cutter of corner radius `corner` whose tip stops at `bottom`: the middle
/// of the steepest such facet's lowest edge region, and how high up the face the corner leaves
/// material, `corner · (1 − cos θ)`. `None` without such a facet.
fn foot_left(sel: &faces::Selected, bottom: f64, corner: f64) -> Option<(Vec2, f64)> {
    let mut worst: Option<(Vec2, f64)> = None;
    for t in sel.touchable() {
        let lo = t.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
        let hi = t.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        if hi - lo <= FLAT_SPAN || (lo - bottom).abs() > SAME_LEVEL {
            continue;
        }
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        let len = n.length();
        if len.is_nan() || len <= 0.0 {
            continue;
        }
        let rise = corner * (1.0 - n.z.abs() / len);
        // The facet's points at its foot, in the plane.
        let foot: Vec<Vec2> = t
            .iter()
            .filter(|p| (p.z - lo).abs() <= SAME_LEVEL)
            .map(|p| p.xy())
            .collect();
        let at = foot.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / foot.len() as f64);
        if worst.is_none_or(|w| rise > w.1) {
            worst = Some((at, rise));
        }
    }
    worst
}

/// The levels evenly spread from just below `top` down to `bottom` (the last), at most `step`
/// apart, top-down.
fn even(top: f64, bottom: f64, step: f64) -> Result<Vec<f64>, StrategyError> {
    let n = ((top - bottom) / step - 1e-9).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_LEVELS as f64) {
        return Err(too_many());
    }
    let n = n as usize;
    Ok((1..=n)
        .map(|k| {
            if k == n {
                bottom
            } else {
                top - (top - bottom) * (k as f64 / n as f64)
            }
        })
        .collect())
}

fn too_many() -> StrategyError {
    StrategyError::new(
        code::TOO_LARGE,
        "/heights/step_down",
        format!("more than {MAX_LEVELS} levels"),
    )
}

/// The levels, as (tip height, limit for the check cutter's tip): those at the heights `even`
/// (from just below `top` down to `bottom`), and with `flat` one at every upward horizontal
/// face's height `f` plus `drop_by` in between, whose limit is `f` itself (so the face is
/// free, not blocked by a rounding); top-down.
fn levels(
    part: &Mesh,
    even: &[f64],
    top: f64,
    bottom: f64,
    drop_by: f64,
    flat: bool,
) -> Result<Vec<(f64, f64)>, StrategyError> {
    let mut out: Vec<(f64, f64)> = even.iter().map(|&z| (z, z - drop_by)).collect();
    if flat {
        let mut floors: Vec<f64> = part
            .iter_triangles()
            .filter_map(|c| {
                let hi = c.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
                let lo = c.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
                let nz = (c[1] - c[0]).cross(c[2] - c[0]).z;
                (hi - lo <= FLAT_SPAN && nz > 0.0).then_some(hi)
            })
            .collect();
        floors.sort_by(f64::total_cmp);
        floors.dedup();
        for f in floors {
            let z = f + drop_by;
            if z < bottom || z >= top || out.iter().any(|l| (l.0 - z).abs() <= SAME_LEVEL) {
                continue;
            }
            if out.len() >= MAX_LEVELS {
                return Err(too_many());
            }
            out.push((z, f));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(out)
}

/// The features the net was too coarse to see, as infos, those near each other on any level
/// as one place.
fn report(missed: &[Missed], radius: f64, spacing: f64, pointer: &str) -> Vec<Diagnostic> {
    // Places: (point, highest level, lowest level, largest rise).
    let mut places: Vec<(Vec2, f64, f64, f64)> = Vec::new();
    for m in missed {
        match places
            .iter_mut()
            .find(|q| (q.0 - m.at).length() <= SAME_PLACE * radius)
        {
            Some(q) => {
                q.1 = q.1.max(m.z);
                q.2 = q.2.min(m.z);
                q.3 = q.3.max(m.rise);
            }
            None => places.push((m.at, m.z, m.z, m.rise)),
        }
    }
    let mut out: Vec<Diagnostic> = places
        .iter()
        .take(MAX_REPORTED)
        .map(|&(at, hi, lo, rise)| {
            let levels = if hi - lo > SAME_LEVEL {
                format!("the levels from z = {} to {}", num(hi), num(lo))
            } else {
                format!("the level z = {}", num(lo))
            };
            Diagnostic {
                severity: Severity::Info,
                code: code::SMALL_FEATURE,
                pointer: pointer.to_owned(),
                message: format!(
                    "the part near ({}, {}) rises up to {} mm above {levels} over less than the \
                     waterline's net spacing ({} mm): no loop goes around it there; the levels \
                     below cut it",
                    num(at.x),
                    num(at.y),
                    num(rise),
                    num(spacing)
                ),
                at: None,
            }
        })
        .collect();
    if places.len() > MAX_REPORTED {
        out.push(Diagnostic {
            severity: Severity::Info,
            code: code::SMALL_FEATURE,
            pointer: pointer.to_owned(),
            message: format!(
                "{} more places rise above a level over less than the net spacing",
                places.len() - MAX_REPORTED
            ),
            at: None,
        });
    }
    out
}

/// The warnings for the moves that stay inside the level's boundary (`tighten`), their sizes
/// the distance to it at least.
fn slack_warnings(spots: &[Spot], radius: f64, pointer: &str) -> Vec<Diagnostic> {
    noted(
        spots,
        radius,
        pointer,
        &|at, levels, by| {
            format!(
                "the loop near ({}, {}) {levels} stays at least {} mm inside the space the \
                 tool could reach: no move closer to the part there could be kept off it or \
                 clear of another stretch of a loop, so material is left beside the loop",
                num(at.x),
                num(at.y),
                num(by)
            )
        },
        &|n| format!("at {n} more places a loop stays inside the space the tool could reach"),
    )
}

/// One warning per place of `spots`, those near each other (within a tool radius) on any level
/// as one place: `one` words a place from its first point, its levels ("on the level z = …")
/// and its largest size on a level; `more` words the count of the places beyond the first
/// [`MAX_REPORTED`].
fn noted(
    spots: &[Spot],
    radius: f64,
    pointer: &str,
    one: &dyn Fn(Vec2, &str, f64) -> String,
    more: &dyn Fn(usize) -> String,
) -> Vec<Diagnostic> {
    // Places: (first point, highest level, lowest level, largest size).
    let mut places: Vec<(Vec2, f64, f64, f64)> = Vec::new();
    for s in spots {
        match places
            .iter_mut()
            .find(|q| (q.0 - s.at).length() <= SAME_PLACE * radius)
        {
            Some(q) => {
                q.1 = q.1.max(s.z);
                q.2 = q.2.min(s.z);
                q.3 = q.3.max(s.size);
            }
            None => places.push((s.at, s.z, s.z, s.size)),
        }
    }
    let warning = |message: String| Diagnostic {
        severity: Severity::Warning,
        code: code::UNREACHABLE,
        pointer: pointer.to_owned(),
        message,
        at: None,
    };
    let mut out: Vec<Diagnostic> = places
        .iter()
        .take(MAX_REPORTED)
        .map(|&(at, hi, lo, size)| {
            let levels = if hi - lo > SAME_LEVEL {
                format!("on the levels from z = {} to {}", num(hi), num(lo))
            } else {
                format!("on the level z = {}", num(lo))
            };
            warning(one(at, &levels, size))
        })
        .collect();
    if places.len() > MAX_REPORTED {
        out.push(warning(more(places.len() - MAX_REPORTED)));
    }
    out
}
