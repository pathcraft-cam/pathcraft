//! A setup's instances placed on its stock (`setups[].nesting`, architecture §3 "Nesting").
//!
//! The pipeline reads a setup's parts through [`placed_parts`]: a part with instances in the
//! setup is, for that setup, all its instances together, in the order of
//! `nesting.instances` (a drawing's curves instance after instance, a solid's triangles
//! likewise), and no longer the part where it lies. Everything after it (the strategies, the
//! part the oracle judges against, the scene) reads the placed parts, so every instance is
//! machined by the part's operations. A setup without instances gets
//! its parts back unchanged.
//!
//! Where a setup is machined or verified, an instance that reaches beyond the stock, seen
//! along the placement's axis, is refused ([`Stock::Holds`]), and then the layout is checked
//! with the parts' outlines ([`check_stored`], `pathcraft_nest::check`). It holds every instance
//! and every part the setup's operations machine without instances, at its own position (a
//! *fixed* part, measured against the instances only).
//!
//! * Two parts that overlap, or come closer than the largest cutting diameter of the operations
//!   that machine either of them, refuse the setup (a `nest_layout` error naming both and the
//!   place): a profile around one would cut into the other. The oracle cannot back this up: the
//!   part a 2D job is verified against is derived from the joined curves (D36), so a cut of one
//!   instance inside another counts as material meant to be removed.
//! * Parts at least that far apart but closer than the separation (the largest tool plus the
//!   gap), and instances on a fixture, a keep-out or a flaw or beyond the stock, are
//!   `nest_layout` warnings.
//! * An instance in another part's hole is `unsupported`.
//! * A part without an outline (a drawing of open curves only) is checked by its boxes: an
//!   instance or fixed part of it whose box comes within the larger cutting diameter of another
//!   part's box refuses the setup.
//!
//! At most [`MAX_REPORTED`] problems are reported, then how many more; the check stops early
//! once that many are found and the setup is refused. `job.nest` (`commands::nest`) packs
//! instances so and runs the same check before it stores them; there every problem refuses.
//!
//! Source: a rigid motion in homogeneous coordinates, a turn about an axis through the origin
//! followed by a move (Shirley and Marschner, *Fundamentals of Computer Graphics*, 3rd ed.,
//! §6.2–6.3), built with [`crate::transform`].

use crate::CommandError;
use crate::code;
use crate::load::Loaded;
use crate::load::PartGeom;
use crate::transform as tf;
use pathcraft_job::Instance;
use pathcraft_job::Placement;
use pathcraft_job::Setup;
use pathcraft_job::StockShape;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::outline;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// How far (mm) an instance may reach beyond the stock before it counts as outside: room for
/// the rounding of a turn.
pub const ON_STOCK_TOL: f64 = 1e-6;

/// The placement as an affine map of the job frame: the turn about the axis through the
/// origin, then the move. A turn by a multiple of 90° is exact (`m::sin_cos_deg`).
pub fn affine(p: &Placement) -> tf::Affine {
    let mut t = tf::about(&tf::turn(p.axis, p.rotation_deg), [0.0; 3]);
    for (row, d) in t.iter_mut().zip(p.offset) {
        row[3] = d;
    }
    t
}

fn setup(loaded: &Loaded, index: usize) -> Result<&Setup, CommandError> {
    loaded
        .job
        .setups
        .get(index)
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))
}

/// `part` (in the job frame) as instance `inst` places it.
fn place(part: &PartGeom, inst: &Instance) -> Result<PartGeom, String> {
    if inst.placement.is_identity() {
        return Ok(part.clone());
    }
    let t = affine(&inst.placement);
    match part {
        PartGeom::Solid(m) => crate::load::transform(m, &t)
            .map(PartGeom::Solid)
            .map_err(|e| e.message),
        PartGeom::Drawing { curves, z } => {
            // A placement keeps the drawing's plane: it turns about the plane's normal and
            // moves within it (`Job::validate`).
            let (curves, _) = crate::load::transform_drawing(curves.clone(), &t)?;
            Ok(PartGeom::Drawing { curves, z: *z })
        }
    }
}

/// Several placed instances of one part as one part: the curves, or the triangles, of each in
/// turn.
fn join(mut placed: Vec<PartGeom>) -> Result<PartGeom, String> {
    if placed.len() == 1
        && let Some(only) = placed.pop()
    {
        return Ok(only);
    }
    let mut all_curves = Vec::new();
    let mut plane = None;
    let mut vertices = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let limit = pathcraft_mesh::stl::Limits::default().max_triangles;
    for p in placed {
        match p {
            PartGeom::Drawing { curves, z } => {
                all_curves.extend(curves);
                plane = Some(z);
            }
            PartGeom::Solid(m) => {
                let base = u32::try_from(vertices.len()).map_err(|_| too_large(limit))?;
                if triangles.len().saturating_add(m.triangle_count()) > limit {
                    return Err(too_large(limit));
                }
                vertices.extend_from_slice(m.vertices());
                for tri in m.triangles() {
                    let mut moved = [0u32; 3];
                    for (o, i) in moved.iter_mut().zip(tri) {
                        *o = base.checked_add(*i).ok_or_else(|| too_large(limit))?;
                    }
                    triangles.push(moved);
                }
            }
        }
    }
    match plane {
        Some(z) => Ok(PartGeom::Drawing {
            curves: all_curves,
            z,
        }),
        None => Mesh::new(vertices, triangles)
            .map(|m| PartGeom::Solid(Arc::new(m)))
            .map_err(|e| e.to_string()),
    }
}

fn too_large(limit: usize) -> String {
    format!("the instances together have more than {limit} triangles")
}

/// Whether [`placed_parts`] refuses instances beyond the stock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stock {
    /// An instance that reaches beyond the stock is an error (machining, verifying).
    Holds,
    /// Instances are placed wherever they lie (looking at the setup).
    Any,
}

/// The parts of setup `setup_index` as the setup machines them: `parts` (parts of the job in
/// the job frame, by id), each part with instances in the setup replaced by its instances
/// together. An instance of a part that `parts` does not hold is left out (a command that
/// reads only some parts).
///
/// With [`Stock::Holds`], the first instance that reaches beyond the stock, seen along its
/// placement's axis (+Z in this build: the stock box in X and Y, with [`ON_STOCK_TOL`]), is an
/// `invalid_job` error at its `placement`.
pub(crate) fn placed_parts(
    loaded: &Loaded,
    setup_index: usize,
    parts: BTreeMap<String, PartGeom>,
    stock: Stock,
) -> Result<BTreeMap<String, PartGeom>, CommandError> {
    placed_parts_with_spans(loaded, setup_index, parts, stock).map(|(parts, _)| parts)
}

/// One instance among a placed part's instances ([`placed_parts_with_spans`]): its id, its box
/// in the job frame and how much of the joined part it is, in order (a solid's triangles, a
/// drawing's curves): instance `k` is the run after those of instances `0..k`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InstanceSpan {
    pub id: String,
    pub bbox: pathcraft_geom::Aabb3,
    pub count: usize,
}

/// Each part's [`InstanceSpan`]s, by part id.
pub(crate) type Spans = BTreeMap<String, Vec<InstanceSpan>>;

/// [`placed_parts`], and for each part with instances its [`InstanceSpan`]s in the order of the
/// joined part: what `view.scene` tells the 3D view so that it can show and pick each instance.
pub(crate) fn placed_parts_with_spans(
    loaded: &Loaded,
    setup_index: usize,
    mut parts: BTreeMap<String, PartGeom>,
    stock: Stock,
) -> Result<(BTreeMap<String, PartGeom>, Spans), CommandError> {
    let s = setup(loaded, setup_index)?;
    let Some(n) = s.nesting.as_ref().filter(|n| !n.instances.is_empty()) else {
        return Ok((parts, BTreeMap::new()));
    };
    // `Job::validate` leaves a setup with instances no other stock than a box.
    let sheet = match (stock, &s.stock.shape) {
        (Stock::Holds, StockShape::Box { min, max }) => Some((*min, *max)),
        _ => None,
    };
    let at = |k: usize| format!("/setups/{setup_index}/nesting/instances/{k}");
    let mut by_part: BTreeMap<&str, Vec<PartGeom>> = BTreeMap::new();
    let mut spans: Spans = BTreeMap::new();
    let mut last: BTreeMap<&str, usize> = BTreeMap::new();
    for (k, inst) in n.instances.iter().enumerate() {
        let Some(part) = parts.get(&inst.part) else {
            continue;
        };
        let placed = place(part, inst).map_err(|e| {
            CommandError::new(code::INVALID_JOB, format!("instance `{}`: {e}", inst.id))
                .at(loaded.locate(&at(k)))
        })?;
        if let Some((min, max)) = sheet {
            on_stock(inst, &placed, min, max)
                .map_err(|e| e.at(loaded.locate(&format!("{}/placement", at(k)))))?;
        }
        spans
            .entry(inst.part.clone())
            .or_default()
            .push(InstanceSpan {
                id: inst.id.clone(),
                bbox: placed.bbox(),
                count: match &placed {
                    PartGeom::Solid(m) => m.triangle_count(),
                    PartGeom::Drawing { curves, .. } => curves.len(),
                },
            });
        by_part.entry(inst.part.as_str()).or_default().push(placed);
        last.insert(inst.part.as_str(), k);
    }
    for (id, placed) in by_part {
        let joined = join(placed).map_err(|e| {
            let k = last.get(id).copied().unwrap_or_default();
            CommandError::new(code::INVALID_JOB, format!("part `{id}`: {e}"))
                .at(loaded.locate(&at(k)))
        })?;
        parts.insert(id.to_owned(), joined);
    }
    Ok((parts, spans))
}

/// An error when `placed`, instance `inst` on the stock, reaches beyond the stock box
/// `[min, max]` in X or Y.
fn on_stock(
    inst: &Instance,
    placed: &PartGeom,
    min: [f64; 3],
    max: [f64; 3],
) -> Result<(), CommandError> {
    let b = placed.bbox();
    let span = [
        ("X", b.min.x, b.max.x, min[0], max[0]),
        ("Y", b.min.y, b.max.y, min[1], max[1]),
    ];
    for (axis, lo, hi, stock_lo, stock_hi) in span {
        // Written so that a NaN counts as outside.
        let inside = lo >= stock_lo - ON_STOCK_TOL && hi <= stock_hi + ON_STOCK_TOL;
        if !inside {
            return Err(CommandError::new(
                code::INVALID_JOB,
                format!(
                    "instance `{}` of part `{}` lies outside the stock: it spans {lo} to {hi} \
                     mm in {axis}, the stock {stock_lo} to {stock_hi} mm",
                    inst.id, inst.part
                ),
            ));
        }
    }
    Ok(())
}

/// The turns nesting gives an instance of a part without `nest_rotations` (whose format default,
/// any turn, is no list a packer can try): the quarter turns, which keep a drawing's axis-aligned
/// edges axis-aligned.
pub const DEFAULT_TURNS: [f64; 4] = [0.0, 90.0, 180.0, 270.0];

/// The turns nesting may give an instance of `part`.
pub(crate) fn turns(part: &pathcraft_job::Part) -> Vec<f64> {
    part.nest_rotations
        .clone()
        .unwrap_or_else(|| DEFAULT_TURNS.to_vec())
}

/// The outline of `part` (job frame, seen along +Z) grown by `grow`; errors are at `pointer`.
pub(crate) fn outline_of(
    part: &PartGeom,
    grow: f64,
    cancel: &pathcraft_geom::Cancel,
    pointer: &str,
) -> Result<outline::Outline, pathcraft_strategy::StrategyError> {
    let shape = match part {
        PartGeom::Drawing { curves, .. } => outline::Part::Drawing(curves),
        PartGeom::Solid(m) => outline::Part::Mesh(m),
    };
    let params = outline::Params {
        axis: pathcraft_geom::UnitVec3::Z,
        grow,
        limits: outline::Limits::default(),
    };
    outline::outline(shape, &params, cancel, pointer)
}

/// The largest cutting diameter (mm) among the operations of setup `s` that machine one of
/// `parts` (an operation's `geometry.part`, or the job's only part): a tool's nominal or
/// measured diameter, whichever is larger, or a laser's spot. `None` when no operation does.
pub(crate) fn tool_diameter(
    job: &pathcraft_job::Job,
    s: &Setup,
    parts: &BTreeSet<String>,
) -> Option<f64> {
    s.operations
        .iter()
        .filter(|op| {
            let part = match (&op.geometry.part, job.parts.as_slice()) {
                (Some(id), _) => Some(id.as_str()),
                (None, [only]) => Some(only.id.as_str()),
                _ => None,
            };
            part.is_some_and(|p| parts.contains(p))
        })
        .filter_map(|op| {
            if let Some(t) = job.tool(&op.tool) {
                Some(t.tool.cutter.diameter().max(t.tool.effective_diameter()))
            } else {
                job.lasers
                    .iter()
                    .find(|l| l.id == op.tool)
                    .map(|l| l.laser.spot_d)
            }
        })
        .filter(|d| d.is_finite())
        .reduce(f64::max)
}

/// A place on the stock no instance may come near: a fixture, a keep-out or a flaw.
#[derive(Debug, Clone)]
pub(crate) struct SheetHole {
    /// What it is, for messages (``fixture `clamp` ``).
    pub what: String,
    /// Its footprint in the job frame (X and Y of its box), whatever its height.
    pub rect: pathcraft_nest::Rect,
}

/// The fixtures, keep-outs and flaws of setup `si`. A fixture in the machine frame is
/// `unsupported` (as the strategies have it).
pub(crate) fn sheet_holes(
    s: &Setup,
    si: usize,
) -> Result<Vec<SheetHole>, pathcraft_strategy::StrategyError> {
    let rect = |min: [f64; 3], max: [f64; 3]| pathcraft_nest::Rect {
        min: pathcraft_geom::Vec2::new(min[0].min(max[0]), min[1].min(max[1])),
        max: pathcraft_geom::Vec2::new(min[0].max(max[0]), min[1].max(max[1])),
    };
    let mut out = Vec::new();
    for (i, f) in s.fixtures.iter().enumerate() {
        let pointer = format!("/setups/{si}/fixtures/{i}");
        if f.frame == pathcraft_job::FixtureFrame::Machine {
            return Err(pathcraft_strategy::StrategyError::new(
                code::UNSUPPORTED,
                format!("{pointer}/frame"),
                "fixtures in the machine frame are not implemented yet",
            ));
        }
        match f.shape {
            pathcraft_job::FixtureShape::Box { min, max } => out.push(SheetHole {
                what: format!("fixture `{}`", f.name),
                rect: rect(min, max),
            }),
        }
    }
    if let Some(n) = &s.nesting {
        for (what, list) in [("keep-out", &n.keep_outs), ("flaw", &n.flaws)] {
            for (i, r) in list.iter().enumerate() {
                match r.shape {
                    pathcraft_job::FixtureShape::Box { min, max } => out.push(SheetHole {
                        what: if r.name.is_empty() {
                            format!("{what} {i}")
                        } else {
                            format!("{what} `{}`", r.name)
                        },
                        rect: rect(min, max),
                    }),
                }
            }
        }
    }
    Ok(out)
}

/// The stock's footprint in the job frame (a box stock), or `None`.
pub(crate) fn sheet(s: &Setup) -> Option<pathcraft_nest::Rect> {
    match &s.stock.shape {
        StockShape::Box { min, max } => Some(pathcraft_nest::Rect {
            min: pathcraft_geom::Vec2::new(min[0], min[1]),
            max: pathcraft_geom::Vec2::new(max[0], max[1]),
        }),
        _ => None,
    }
}

/// The placement of an instance for the outline checks (+Z: `Job::validate` refuses others).
pub(crate) fn flat(p: &Placement) -> pathcraft_nest::Placement {
    pathcraft_nest::Placement {
        angle_deg: p.rotation_deg,
        offset: pathcraft_geom::Vec2::new(p.offset[0], p.offset[1]),
    }
}

/// The most layout problems reported; the rest are counted.
pub const MAX_REPORTED: usize = 20;

/// A problem of a layout: its message, the pointer of the instance's placement (or of the
/// part machined where it lies) and whether it refuses the setup.
pub(crate) struct LayoutProblem {
    pub message: String,
    pub pointer: String,
    pub refuses: bool,
}

/// What [`check_layout`] found.
pub(crate) struct Layout {
    /// The first [`MAX_REPORTED`] problems.
    pub problems: Vec<LayoutProblem>,
    /// The smallest gap measured (`pathcraft_nest::check::Report::min_gap`).
    pub min_gap: Option<f64>,
    /// Problems beyond `problems`, counted.
    pub more: usize,
    /// The check stopped once the setup was refused: there may be more.
    pub stopped: bool,
    /// A problem that refuses the setup was found (the first is among `problems`).
    pub decisive: bool,
}

impl Layout {
    /// Whether a problem refuses the setup.
    pub fn refused(&self) -> bool {
        self.decisive || self.problems.iter().any(|p| p.refuses)
    }

    /// "N more problems", when there are.
    pub fn more_note(&self) -> Option<String> {
        match (self.more, self.stopped) {
            (0, false) => None,
            (n, false) => Some(format!("and {n} more layout problems")),
            (0, true) => Some(
                "and possibly more layout problems: the check stopped once the layout was refused"
                    .to_owned(),
            ),
            (n, true) => Some(format!(
                "and {n} more layout problems at least: the check stopped once the layout was refused"
            )),
        }
    }
}

/// What a layout is held to.
pub(crate) struct Rules<'a> {
    /// The distance (mm) parts keep, and where it comes from (for messages).
    pub separation: f64,
    pub why: &'a str,
    /// Each part's largest cutting diameter ([`cutting`]): two parts closer than the larger of
    /// theirs refuse the layout.
    pub cutting: &'a BTreeMap<String, f64>,
    /// Every finding refuses (`job.nest`'s check of what it would store).
    pub all_refuse: bool,
}

/// A part the setup machines without instances, where it lies: its id and index in the job.
#[derive(Debug, Clone)]
pub(crate) struct Fixed {
    pub part: String,
    pub index: usize,
}

/// The parts the operations of setup `s` machine (an operation's `geometry.part`, or the job's
/// only part).
pub(crate) fn machined<'a>(job: &'a pathcraft_job::Job, s: &'a Setup) -> BTreeSet<&'a str> {
    s.operations
        .iter()
        .filter_map(|op| match (&op.geometry.part, job.parts.as_slice()) {
            (Some(id), _) => Some(id.as_str()),
            (None, [only]) => Some(only.id.as_str()),
            _ => None,
        })
        .collect()
}

/// The parts setup `s` machines that have none of `instances`: they are machined where they lie.
pub(crate) fn fixed_parts(
    job: &pathcraft_job::Job,
    s: &Setup,
    instances: &[Instance],
) -> Vec<Fixed> {
    machined(job, s)
        .into_iter()
        .filter(|id| !instances.iter().any(|i| i.part == *id))
        .filter_map(|id| {
            let index = job.parts.iter().position(|p| p.id == id)?;
            Some(Fixed {
                part: id.to_owned(),
                index,
            })
        })
        .collect()
}

/// Each part's largest cutting diameter among the operations of setup `s` ([`tool_diameter`]),
/// for the parts some operation machines.
pub(crate) fn cutting(job: &pathcraft_job::Job, s: &Setup) -> BTreeMap<String, f64> {
    job.parts
        .iter()
        .filter_map(|p| {
            let one = BTreeSet::from([p.id.clone()]);
            tool_diameter(job, s, &one).map(|d| (p.id.clone(), d))
        })
        .collect()
}

/// One part in the layout check.
struct Entry<'a> {
    name: String,
    part: &'a str,
    pointer: String,
    outline: &'a outline::Outline,
    placement: pathcraft_nest::Placement,
    fixed: bool,
}

/// Checks the layout of `instances` and `fixed` parts of setup `si` (`pathcraft_nest::check`)
/// with the parts' true `outlines` (by part id) against `rules` (module docs), and that no
/// instance lies in another's hole (`outline::check_holes`, an `unsupported` error; not looked
/// for when the check stopped early).
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_layout(
    si: usize,
    instances: &[Instance],
    fixed: &[Fixed],
    outlines: &BTreeMap<String, outline::Outline>,
    sheet: pathcraft_nest::Rect,
    holes: &[SheetHole],
    rules: &Rules<'_>,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Layout, pathcraft_strategy::StrategyError> {
    use pathcraft_nest::check::Finding;
    use pathcraft_nest::check::Other;
    let mut entries = Vec::new();
    for (k, inst) in instances.iter().enumerate() {
        if let Some(o) = outlines.get(&inst.part) {
            entries.push(Entry {
                name: format!("instance `{}` (part `{}`)", inst.id, inst.part),
                part: &inst.part,
                pointer: format!("/setups/{si}/nesting/instances/{k}/placement"),
                outline: o,
                placement: flat(&inst.placement),
                fixed: false,
            });
        }
    }
    for f in fixed {
        if let Some(o) = outlines.get(&f.part) {
            entries.push(Entry {
                name: format!(
                    "part `{}` (machined where it lies, without instances)",
                    f.part
                ),
                part: &f.part,
                pointer: format!("/parts/{}", f.index),
                outline: o,
                placement: pathcraft_nest::Placement {
                    angle_deg: 0.0,
                    offset: pathcraft_geom::Vec2::new(0.0, 0.0),
                },
                fixed: true,
            });
        }
    }
    let placed: Vec<pathcraft_nest::check::Placed> = entries
        .iter()
        .map(|e| pathcraft_nest::check::Placed {
            regions: &e.outline.regions,
            placement: e.placement,
            fixed: e.fixed,
        })
        .collect();
    // The least distance between two parts: the larger cutting diameter of the two.
    let hard = |a: usize, b: usize| {
        let d = |k: usize| {
            entries
                .get(k)
                .and_then(|e| rules.cutting.get(e.part))
                .copied()
                .unwrap_or(0.0)
        };
        d(a).max(d(b))
    };
    let refuses = |f: &Finding| {
        rules.all_refuse
            || match f {
                Finding::Overlap {
                    other: Other::Part(_),
                    ..
                } => true,
                Finding::TooClose {
                    part,
                    other: Other::Part(o),
                    gap,
                    ..
                } => *gap < hard(*part, *o) - pathcraft_nest::check::SLACK,
                _ => false,
            }
    };
    let rects: Vec<pathcraft_nest::Rect> = holes.iter().map(|h| h.rect).collect();
    let pointer = format!("/setups/{si}/nesting/instances");
    let report = pathcraft_nest::check::check(
        &placed,
        sheet,
        &rects,
        rules.separation,
        MAX_REPORTED,
        &refuses,
        cancel,
    )
    .map_err(|e| nest_error(e, &pointer, |k| entries.get(k).map(|e| e.pointer.clone())))?;
    let name = |k: usize| entries.get(k).map(|e| e.name.clone()).unwrap_or_default();
    let other = |o: &Other| match o {
        Other::Part(k) => name(*k),
        Other::Hole(h) => holes.get(*h).map(|h| h.what.clone()).unwrap_or_default(),
    };
    let (separation, why) = (rules.separation, rules.why);
    let mut problems = Vec::new();
    for f in &report.findings {
        let refused = refuses(f);
        let (part, message) = match f {
            Finding::OffSheet { part, extent } => (
                *part,
                format!(
                    "{} reaches beyond the stock: its outline spans {} to {}",
                    name(*part),
                    extent.min,
                    extent.max
                ),
            ),
            Finding::Overlap {
                part,
                other: o @ Other::Part(_),
                at,
            } if refused && !rules.all_refuse => (
                *part,
                format!(
                    "{} overlaps {} near {at}: a cut of one would go through the other",
                    name(*part),
                    other(o)
                ),
            ),
            Finding::Overlap { part, other: o, at } => (
                *part,
                format!("{} overlaps {} near {at}", name(*part), other(o)),
            ),
            Finding::TooClose {
                part,
                other: o @ Other::Part(k),
                gap,
                at,
            } if refused && !rules.all_refuse => (
                *part,
                format!(
                    "{} comes {gap} mm from {} near {at}, less than the {} mm cutting diameter of the operations machining them: a profile around one would cut into the other; nesting keeps {separation} mm ({why})",
                    name(*part),
                    other(o),
                    hard(*part, *k)
                ),
            ),
            Finding::TooClose {
                part,
                other: o,
                gap,
                at,
            } => (
                *part,
                format!(
                    "{} comes {gap} mm from {} near {at}; nesting keeps {separation} mm ({why})",
                    name(*part),
                    other(o)
                ),
            ),
        };
        problems.push(LayoutProblem {
            message,
            pointer: entries
                .get(part)
                .map(|e| e.pointer.clone())
                .unwrap_or_default(),
            refuses: refused,
        });
    }
    // A part inside another's hole is not supported (M5.18).
    if !report.stopped {
        let holed: Vec<outline::Placed> = entries
            .iter()
            .map(|e| outline::Placed {
                outline: e.outline,
                placement: outline::Placement {
                    angle_deg: e.placement.angle_deg,
                    offset: e.placement.offset,
                },
                pointer: &e.pointer,
            })
            .collect();
        outline::check_holes(&holed, &outline::Limits::default(), cancel, &pointer)?;
    }
    Ok(Layout {
        problems,
        min_gap: report.min_gap,
        more: report.more,
        stopped: report.stopped,
        decisive: report.decisive,
    })
}

/// A [`pathcraft_nest::NestError`] as a strategy error: at the item's pointer (`at`) or at
/// `pointer`.
pub(crate) fn nest_error(
    e: pathcraft_nest::NestError,
    pointer: &str,
    at: impl Fn(usize) -> Option<String>,
) -> pathcraft_strategy::StrategyError {
    use pathcraft_nest::NestError;
    let place = |item: Option<usize>| item.and_then(&at).unwrap_or_else(|| pointer.to_owned());
    match e {
        NestError::Invalid { item, message } => {
            pathcraft_strategy::StrategyError::new(code::INVALID_VALUE, place(item), message)
        }
        NestError::TooLarge { item, message } => {
            pathcraft_strategy::StrategyError::new(code::TOO_LARGE, place(item), message)
        }
        NestError::Cancelled => {
            pathcraft_strategy::StrategyError::new(code::CANCELLED, pointer, "cancelled")
        }
    }
}

/// The layout check of a setup's stored placements, where it is machined (`job.run`,
/// `toolpath.generate`, `gcode.verify`), with the parts the setup machines without instances
/// where they lie (module docs): a layout that refuses is a `nest_layout` error at the first
/// refusing problem, every problem in its diagnostics; otherwise each problem is a `nest_layout`
/// warning at its placement. An instance in another's hole is `unsupported`. `parts` are the
/// job's parts in the job frame, before placing.
pub(crate) fn check_stored(
    loaded: &Loaded,
    si: usize,
    parts: &BTreeMap<String, PartGeom>,
    cancel: &pathcraft_geom::Cancel,
    diagnostics: &mut Vec<crate::Diagnostic>,
) -> Result<(), CommandError> {
    let s = setup(loaded, si)?;
    let Some(n) = s.nesting.as_ref().filter(|n| !n.instances.is_empty()) else {
        return Ok(());
    };
    let Some(sheet) = sheet(s) else {
        return Ok(());
    };
    let fail = |e: pathcraft_strategy::StrategyError| crate::pipeline::strategy_error(loaded, e);
    let holes = sheet_holes(s, si).map_err(fail)?;
    let fixed = fixed_parts(&loaded.job, s, &n.instances);
    let mut ids: BTreeSet<String> = n.instances.iter().map(|i| i.part.clone()).collect();
    ids.extend(fixed.iter().map(|f| f.part.clone()));
    let mut outlines = BTreeMap::new();
    let mut unchecked: BTreeMap<String, String> = BTreeMap::new();
    for id in &ids {
        let (Some(pi), Some(geom)) = (
            loaded.job.parts.iter().position(|p| &p.id == id),
            parts.get(id),
        ) else {
            continue;
        };
        match outline_of(geom, 0.0, cancel, &format!("/parts/{pi}")) {
            Ok(o) => {
                outlines.insert(id.clone(), o);
            }
            Err(e) if e.code == code::CANCELLED => return Err(crate::cancelled()),
            // A part without an outline (a drawing of open curves only) is checked by its boxes
            // below; say that its outline is not.
            Err(e) => {
                diagnostics.push(crate::Diagnostic::new(
                    crate::Severity::Warning,
                    code::NEST_LAYOUT,
                    format!(
                        "the layout of part `{id}` and its instances is checked by their boxes \
                         only: {}",
                        e.message
                    ),
                    Some(loaded.locate(&e.pointer)),
                ));
                unchecked.insert(id.clone(), e.message);
            }
        }
    }
    let tool = tool_diameter(&loaded.job, s, &ids);
    let separation = tool.unwrap_or(0.0) + n.gap;
    let why = match tool {
        Some(d) => format!("the largest tool's {d} mm plus the gap of {} mm", n.gap),
        None => format!("the gap of {} mm; no operation machines these parts", n.gap),
    };
    let cutting = cutting(&loaded.job, s);
    if let Some((message, pointer)) = box_conflict(
        si,
        &n.instances,
        &fixed,
        parts,
        &unchecked,
        &cutting,
        cancel,
    )? {
        let mut e = CommandError::new(
            code::NEST_LAYOUT,
            format!(
                "the layout of setup `{}` may cut parts into each other, so it is not machined: \
                 {message}; move the parts apart",
                s.id
            ),
        )
        .at(loaded.locate(&pointer));
        e.diagnostics = std::mem::take(diagnostics);
        return Err(e);
    }
    let rules = Rules {
        separation,
        why: &why,
        cutting: &cutting,
        all_refuse: false,
    };
    let layout = check_layout(
        si,
        &n.instances,
        &fixed,
        &outlines,
        sheet,
        &holes,
        &rules,
        cancel,
    )
    .map_err(fail)?;
    let note = layout.more_note();
    let refused = layout.refused();
    let mut found: Vec<crate::Diagnostic> = layout
        .problems
        .iter()
        .map(|p| {
            let severity = if p.refuses {
                crate::Severity::Error
            } else {
                crate::Severity::Warning
            };
            crate::Diagnostic::new(
                severity,
                code::NEST_LAYOUT,
                p.message.clone(),
                Some(loaded.locate(&p.pointer)),
            )
        })
        .collect();
    if let Some(note) = note {
        let severity = if refused {
            crate::Severity::Error
        } else {
            crate::Severity::Warning
        };
        found.push(crate::Diagnostic::new(
            severity,
            code::NEST_LAYOUT,
            note,
            None,
        ));
    }
    if refused {
        // The first refusing problem is always kept (`pathcraft_nest::check::Report::decisive`).
        let first = layout.problems.iter().find(|p| p.refuses);
        let mut e = CommandError::new(
            code::NEST_LAYOUT,
            format!(
                "the layout of setup `{}` would cut parts into each other, so it is not \
                 machined: {}; move the parts apart or nest the setup again",
                s.id,
                first.map_or("two parts come closer than their tool's diameter", |p| {
                    p.message.as_str()
                })
            ),
        );
        if let Some(first) = first {
            e = e.at(loaded.locate(&first.pointer));
        }
        e.diagnostics = std::mem::take(diagnostics);
        e.diagnostics.extend(found);
        return Err(e);
    }
    diagnostics.extend(found);
    Ok(())
}

/// The box (job frame, X and Y) that holds `b` turned and moved by `pl`.
fn placed_box(b: pathcraft_geom::Aabb3, pl: &pathcraft_nest::Placement) -> pathcraft_geom::Aabb2 {
    use pathcraft_geom::Vec2;
    let corners = [
        Vec2::new(b.min.x, b.min.y),
        Vec2::new(b.max.x, b.min.y),
        Vec2::new(b.max.x, b.max.y),
        Vec2::new(b.min.x, b.max.y),
    ]
    .map(|c| pl.apply(c));
    let mut out = pathcraft_geom::Aabb2 {
        min: corners[0],
        max: corners[0],
    };
    for c in &corners[1..] {
        out.min = out.min.min(*c);
        out.max = out.max.max(*c);
    }
    out
}

/// For parts without an outline (`unchecked`, by id with the reason): the first instance or
/// fixed part of one whose box comes within the larger cutting diameter of another's box (the
/// conservative stand-in for the outline check), as a message and the pointer of its placement.
/// Pairs of two fixed parts are not compared.
#[allow(clippy::too_many_arguments)]
fn box_conflict(
    si: usize,
    instances: &[Instance],
    fixed: &[Fixed],
    parts: &BTreeMap<String, PartGeom>,
    unchecked: &BTreeMap<String, String>,
    cutting: &BTreeMap<String, f64>,
    cancel: &pathcraft_geom::Cancel,
) -> Result<Option<(String, String)>, CommandError> {
    if unchecked.is_empty() {
        return Ok(None);
    }
    // (name, part, pointer, box, fixed)
    let mut boxes = Vec::new();
    for (k, inst) in instances.iter().enumerate() {
        if let Some(g) = parts.get(&inst.part) {
            boxes.push((
                format!("instance `{}` (part `{}`)", inst.id, inst.part),
                inst.part.as_str(),
                format!("/setups/{si}/nesting/instances/{k}/placement"),
                placed_box(g.bbox(), &flat(&inst.placement)),
                false,
            ));
        }
    }
    for f in fixed {
        if let Some(g) = parts.get(&f.part) {
            let b = g.bbox();
            boxes.push((
                format!(
                    "part `{}` (machined where it lies, without instances)",
                    f.part
                ),
                f.part.as_str(),
                format!("/parts/{}", f.index),
                pathcraft_geom::Aabb2 {
                    min: pathcraft_geom::Vec2::new(b.min.x, b.min.y),
                    max: pathcraft_geom::Vec2::new(b.max.x, b.max.y),
                },
                true,
            ));
        }
    }
    let d = |part: &str| cutting.get(part).copied().unwrap_or(0.0);
    let mut compared = 0usize;
    for (i, a) in boxes.iter().enumerate() {
        let Some(why) = unchecked.get(a.1) else {
            continue;
        };
        for (j, b) in boxes.iter().enumerate() {
            if i == j || (a.4 && b.4) {
                continue;
            }
            compared = compared.saturating_add(1);
            if compared.is_multiple_of(4096) && cancel.check().is_err() {
                return Err(crate::cancelled());
            }
            let reach = d(a.1).max(d(b.1));
            let near = a.3.min.x <= b.3.max.x + reach
                && b.3.min.x <= a.3.max.x + reach
                && a.3.min.y <= b.3.max.y + reach
                && b.3.min.y <= a.3.max.y + reach;
            if near {
                return Ok(Some((
                    format!(
                        "{} has no outline to check ({why}), and its box comes within the {reach} \
                         mm cutting diameter of {}'s box",
                        a.0, b.0
                    ),
                    a.2.clone(),
                )));
            }
        }
    }
    Ok(None)
}
