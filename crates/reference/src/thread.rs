//! Each thread of a setup as data (docs/oracle.md §2c item 4, M5.42b): what the oracle judges a
//! thread mill's program against, read from the job alone.
//!
//! A `thread` operation cuts an ISO metric thread (the ISO 68-1 basic profile of its `major_d`
//! and `pitch`) at every full circle its selection names (architecture §3, the `thread` row and
//! "The thread's contract"). The reference reads that independently of `strategy::thread`:
//!
//! - **The circles** come from the reference's own selection reading ([`select::curves`],
//!   [`select::circle`]), as drilling's do: a selected curve that is not a full circle is not a
//!   thread, and a circle whose diameter lies outside `diameters` (each end widened by 1e-9 mm)
//!   is not one either. A selection that leaves no circle is `nothing_to_cut`. A kept circle
//!   must fit the thread, to within [`SIZE_FIT`] for drawing rounding: a drilled hole
//!   (`internal`) in `[D₁ − SIZE_FIT, D)`, a boss (`external`) in `(D₁, D + SIZE_FIT]`, else an
//!   error.
//! - **The crest** ends at the drawn diameter (D116): around a boss at `min(D, drawn)`, inside
//!   a hole at `max(D₁, drawn)`. A blank made to its tolerance class (an M10 6g bolt's major
//!   diameter is 9.732–9.968) is then no gouge, and a cut past the drawn crest still is. The
//!   circle's diameter enters the thread nowhere else.
//! - **On a 3D part's faces** (D139, M5.55): a `faces` selection names the wall of one hole or
//!   boss (a STEP face by index; on a mesh part a triangle's face, the whole smooth surface when
//!   it is a facet of one). The reference fits the cylinder they lie on itself
//!   (`pathcraft_mesh::cylinder::fit`, the owner's tolerances) from the part's solid
//!   (`PartView::solid`, never `engine::faces`); its diameter stands for the drawn circle's, its
//!   side must be the operation's, its axis +Z (`unsupported_axis_mode` otherwise), and its
//!   extent along the axis gives `heights.bottom` and `heights.top` where the job gives none
//!   (given ones outside it are an error). `diameters` filters a drawing's circles only.
//! - **The root** may lie deeper than the basic profile's, its flanks run on (D116 (c)): a
//!   nut's past `D` up to the fundamental triangle's tip, `D + H/4` ([`ROOT_PAST_D`]: ISO 965-1
//!   sets no maximum for a nut's major diameter, and past the tip the flanks themselves would
//!   be cut); a bolt's below `D₁` down to `d₃ = D₁ − H/6` ([`ROOT_BELOW_D1`]: the root of ISO
//!   965-1's rounded design profile, `R = H/6`). The owner decided these values on 2026-12-20
//!   (M5.58). A cut past the limit is a gouge.
//! - **The axis** runs through the circle's centre along the operation's tool axis, which must
//!   be +Z (`unsupported_axis_mode` otherwise, AGENTS.md rule 7).
//! - **The Z range** runs from `z_lo`, half a pitch below the lowest tooth's centre plane with
//!   the tip at `heights.bottom`, to `heights.top` (default the stock top). Within the ring the
//!   lowest groove reaches no lower than `3P/8` below that centre plane (its width at `D₁` is
//!   `3P/4`), so a correct program stays `P/8` inside the range.
//! - **The phase.** The job's contract is that every pass's tip passes `heights.bottom`,
//!   modulo `P`, on the +X side of the axis. The lowest tooth's centre plane then lies at
//!   `z_c = heights.bottom + c₀` there, `c₀` its height above the tip. The tooth is symmetric
//!   about that plane and the helix is symmetric under the half-turn about its normal through
//!   that point, so the groove it cuts is centred on `z_c` at `θ = 0`. The groove's floor is
//!   the major flat for a nut and the minor flat for a bolt; the oracle's `phase_z` is the
//!   middle of the minor flat at `θ = 0`, so it is `z_c − P/2` inside and `z_c` outside.
//! - **`c₀`** is computed here from the thread mill's raw fields, never from the tool crate's
//!   shape helpers: the lowest tooth's lower flank meets the neck at the tip, so
//!   `c₀ = e + (R − rₙ)·t`, with `R` and `rₙ` the crest and neck radii, `t = tan(α/2)` for the
//!   form angle `α`, and `e` the flank's axial distance from the centre plane at `R`: `w/2` for
//!   a flat crest of width `w`, `ρ꜀(1/cos(α/2) − t)` for a crest rounded with radius `ρ꜀`. The
//!   tooth count and the tool's pitch do not enter: tooth 0 is at the tip.
//!
//! Source: ISO 68-1 (basic profile: `H = √3/2·P`, minor diameter `D₁ = D − 2·5/8·H`, flats of
//! `P/8` at `D` and `P/4` at `D₁`), in our own words; the circular helix and its symmetry under
//! the half-turn about a normal line (elementary geometry); the circle tangent to two lines
//! (elementary geometry), for the rounded crest's `e`.

use crate::Error;
use crate::PartView;
use crate::code;
use crate::op_part;
use crate::select;
use pathcraft_geom::m;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::ThreadHand;
use pathcraft_job::ThreadSide;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;

/// A diameter filter's slack (mm), as drilling's.
const DIAMETER_SLACK: f64 = 1e-9;

/// How far (mm) a hole may fall below `D₁`, or a boss stand above `D`, for drawing rounding: an
/// M6 hole drawn at 4.917 against `D₁ = 4.9175`. The job contract's window (architecture §3).
pub const SIZE_FIT: f64 = 0.01;

/// How far a nut's root may lie past `D`, on the radius, as a fraction of `H`: `H/8`, where
/// the flanks meet (D116 (c); decided by the owner on 2026-12-20).
pub const ROOT_PAST_D: f64 = 1.0 / 8.0;

/// How far a bolt's root may lie below `D₁`, on the radius, as a fraction of `H`: `H/12`, down
/// to `d₃ = D₁ − H/6` (D116 (c); decided by the owner on 2026-12-20).
pub const ROOT_BELOW_D1: f64 = 1.0 / 12.0;

/// The deepest root's diameter of a thread (D116 (c)): `D + 2·ROOT_PAST_D·H` for a nut,
/// `D₁ − 2·ROOT_BELOW_D1·H` for a bolt.
pub fn root_d(major_d: f64, pitch: f64, side: ThreadSide) -> f64 {
    let h = 0.75f64.sqrt() * pitch;
    match side {
        ThreadSide::Internal => major_d + 2.0 * ROOT_PAST_D * h,
        ThreadSide::External => minor_d(major_d, pitch) - 2.0 * ROOT_BELOW_D1 * h,
    }
}

/// One thread as the oracle takes it (`pathcraft_oracle::thread::ThreadSpec`, field for
/// field; this crate cannot name the oracle's type), in the setup's workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    /// A point on the axis: the circle's centre at `z = 0`.
    pub axis_point: [f64; 3],
    /// The axis's direction: +Z, the only one v1 derives.
    pub axis_dir: [f64; 3],
    /// Major (nominal) diameter `D` (mm).
    pub major_d: f64,
    /// Pitch `P` (mm).
    pub pitch: f64,
    /// The crest's diameter (mm): `min(D, drawn)` around a boss, `max(D₁, drawn)` in a hole
    /// (D116). The basic profile is cut off there.
    pub crest_d: f64,
    /// The deepest root's diameter (mm), [`root_d`] (D116 (c)): a root between the basic one
    /// and this is no gouge.
    pub root_d: f64,
    pub hand: ThreadHand,
    pub side: ThreadSide,
    /// The thread runs from `z_lo` to `z_hi` along the axis (mm).
    pub z_lo: f64,
    pub z_hi: f64,
    /// The height at which the middle of the minor-diameter flat lies on the half-plane
    /// `θ = 0` (+X from the axis).
    pub phase_z: f64,
    /// The operation, as a JSON pointer into the job.
    pub operation: String,
    /// The circle's index among the drawing's curves.
    pub curve: usize,
}

/// The minor diameter of the ISO 68-1 basic profile, `D₁ = D − 2·(5/8)·H`, `H = (√3/2)·P`.
pub fn minor_d(major_d: f64, pitch: f64) -> f64 {
    major_d - 1.25 * (0.75f64.sqrt() * pitch)
}

/// Every thread of setup `setup`'s enabled `thread` operations, in operation order and, within
/// one, in curve order. `parts` gives each part by id in the setup's workpiece frame;
/// `stock_top` is the stock's top there, `heights.top`'s default. Reads the job only, never a
/// toolpath.
pub fn setup_threads<'p>(
    job: &Job,
    setup: usize,
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
    stock_top: f64,
) -> Result<Vec<Thread>, Error> {
    let Some(s) = job.setups.get(setup) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (j, op) in s.operations.iter().enumerate() {
        let OpKind::Thread(t) = &op.kind else {
            continue;
        };
        if !op.enabled {
            continue;
        }
        let at = format!("/setups/{setup}/operations/{j}");
        // The numbers validation checks, checked again: a thread the oracle cannot read must
        // not reach it.
        let (major_d, pitch) = (t.major_d, t.pitch);
        if !(major_d.is_finite() && pitch.is_finite() && pitch > 0.0 && pitch < major_d) {
            return Err(Error::new(
                code::INVALID_VALUE,
                format!("{at}/kind/thread"),
                format!("a thread needs 0 < pitch < major_d, has {pitch} and {major_d}"),
            ));
        }
        match &op.tool_axis {
            ToolAxis::Fixed([x, y, z]) if *x == 0.0 && *y == 0.0 && *z == 1.0 => {}
            _ => {
                return Err(Error::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    format!("{at}/tool_axis"),
                    "a thread is derived along a +Z tool axis only",
                ));
            }
        }
        let c0 = lowest_tooth_centre(job, op, &at)?;
        // A thread on a 3D part's faces (D139): its cylinder and its heights.
        let on_faces = match &op.geometry.select {
            pathcraft_job::Selection::Faces(entries) => {
                Some(faces_target(job, setup, op, t, entries, parts, &at)?)
            }
            _ => None,
        };
        let bottom = match on_faces {
            Some(f) => f.bottom,
            None => finite(op.heights.bottom, &at, "bottom")?.ok_or_else(|| {
                Error::new(
                    code::INVALID_JOB,
                    format!("{at}/heights/bottom"),
                    "a thread needs heights.bottom: the lowest point of the tool's tip",
                )
            })?,
        };
        let z_hi = match (on_faces, finite(op.heights.top, &at, "top")?) {
            (Some(f), _) => f.top,
            (None, Some(top)) => top,
            (None, None) if stock_top.is_finite() => stock_top,
            (None, None) => {
                return Err(Error::new(
                    code::INVALID_VALUE,
                    format!("{at}/heights/top"),
                    format!("no heights.top, and the stock top {stock_top} is not finite"),
                ));
            }
        };
        let z_c = bottom + c0;
        let z_lo = z_c - 0.5 * pitch;
        if !(z_lo.is_finite() && z_hi > z_lo) {
            return Err(Error::new(
                code::INVALID_JOB,
                format!("{at}/heights"),
                format!(
                    "the thread would be empty: half a pitch below the lowest tooth's centre \
                     ({z_lo}) is not below heights.top ({z_hi})"
                ),
            ));
        }
        let phase_z = match t.side {
            ThreadSide::Internal => z_c - 0.5 * pitch,
            ThreadSide::External => z_c,
        };
        // The circles: a drawing's selected full circles within `diameters`, or the faces'
        // cylinder (one, its diameter in place of a drawn one; `diameters` filters circles).
        let mut circles: Vec<(usize, pathcraft_geom::Vec2, f64)> = Vec::new();
        if let Some(f) = on_faces {
            circles.push((0, f.centre, f.diameter));
        } else {
            let Some(curves) = op_part(job, op).and_then(parts).and_then(|p| p.curves) else {
                return Err(Error::new(
                    code::INVALID_VALUE,
                    format!("{at}/geometry/part"),
                    "a thread is cut at the circles of a 2D drawing (DXF or SVG) or on a 3D \
                     part's cylindrical faces",
                ));
            };
            for (i, curve) in select::curves(curves, &op.geometry.select, &at)? {
                // A curve that is not a full circle is no thread, as for drilling.
                let Some((centre, dia)) = select::circle(curve) else {
                    continue;
                };
                if let Some([lo, hi]) = t.diameters
                    && (dia < lo - DIAMETER_SLACK || dia > hi + DIAMETER_SLACK)
                {
                    continue;
                }
                circles.push((i, centre, dia));
            }
        }
        let d1 = minor_d(major_d, pitch);
        let before = out.len();
        for (i, centre, dia) in circles {
            let fits = match t.side {
                ThreadSide::Internal => dia >= d1 - SIZE_FIT && dia < major_d,
                ThreadSide::External => dia > d1 && dia <= major_d + SIZE_FIT,
            };
            if !fits {
                let (what, range) = match t.side {
                    ThreadSide::Internal => (
                        "hole",
                        format!("at least {} and below {major_d}", d1 - SIZE_FIT),
                    ),
                    ThreadSide::External => (
                        "boss",
                        format!("above {d1} and at most {}", major_d + SIZE_FIT),
                    ),
                };
                return Err(Error::new(
                    code::INVALID_VALUE,
                    format!("{at}/geometry/select"),
                    format!(
                        "{}, a circle of diameter {dia}, does not fit a thread of diameter \
                         {major_d} and pitch {pitch}: its {what} must be {range}",
                        if on_faces.is_some() {
                            "the selected faces' cylinder".to_string()
                        } else {
                            format!("curve {i}")
                        }
                    ),
                ));
            }
            // The crest ends at the drawn diameter (D116), never past the basic profile's.
            let crest_d = match t.side {
                ThreadSide::Internal => dia.max(d1),
                ThreadSide::External => dia.min(major_d),
            };
            out.push(Thread {
                axis_point: [centre.x, centre.y, 0.0],
                axis_dir: [0.0, 0.0, 1.0],
                major_d,
                pitch,
                crest_d,
                root_d: root_d(major_d, pitch, t.side),
                hand: t.hand,
                side: t.side,
                z_lo,
                z_hi,
                phase_z,
                operation: at.clone(),
                curve: i,
            });
        }
        if out.len() == before {
            return Err(Error::new(
                code::NOTHING_TO_CUT,
                format!("{at}/geometry/select"),
                "the selection names no full circle to thread (within `diameters`)",
            ));
        }
    }
    Ok(out)
}

/// A thread's target on a 3D part's faces (D139): the cylinder's centre in the plane and
/// diameter, and the heights the thread runs between.
#[derive(Debug, Clone, Copy)]
struct OnFaces {
    centre: pathcraft_geom::Vec2,
    diameter: f64,
    bottom: f64,
    top: f64,
}

/// The reference's own reading of a thread's `faces` selection (D139, architecture §3 "A
/// thread's faces"), from the job and the part's solid alone (`PartView::solid`, in the
/// workpiece frame): each entry names a STEP face by index, or, on a mesh part, the face of a
/// triangle, the whole smooth surface when that face is a facet of one
/// (`PlanarFaces::surfaces`), no two entries the same; the named triangles lie on one cylinder
/// (`pathcraft_mesh::cylinder::fit`, the owner's tolerances); its axis is +Z within
/// `cylinder::ANGLE_TOL` (`unsupported_axis_mode` otherwise, rule 7); `side` agrees with the
/// faces (a hole is `internal`, a boss `external`); given heights lie within the faces' extent
/// along the axis (by `cylinder::RADIAL_TOL`), and missing ones are that extent.
fn faces_target<'p>(
    job: &Job,
    setup: usize,
    op: &pathcraft_job::Operation,
    t: &pathcraft_job::Thread,
    entries: &[u32],
    parts: &dyn Fn(&str) -> Option<PartView<'p>>,
    at: &str,
) -> Result<OnFaces, Error> {
    use pathcraft_mesh::cylinder::ANGLE_TOL;
    use pathcraft_mesh::cylinder::CylinderSide;
    use pathcraft_mesh::cylinder::RADIAL_TOL;
    let select = format!("{at}/geometry/select/faces");
    let invalid = |at: String, m: String| Error::new(code::INVALID_JOB, at, m);
    let part = op_part(job, op).ok_or_else(|| {
        Error::new(
            code::INVALID_VALUE,
            format!("{at}/geometry/part"),
            "a thread on faces names its 3D part",
        )
    })?;
    let solid = parts(part).and_then(|v| v.solid).ok_or_else(|| {
        Error::new(
            code::UNSUPPORTED,
            select.clone(),
            format!("the faces of part `{part}` cannot be read here: its solid is not given"),
        )
    })?;
    let file = job.parts.iter().find(|p| p.id == part);
    if op.geometry.faces_sha256.as_deref() != file.map(|f| f.source.sha256.as_str()) {
        return Err(invalid(
            format!("{at}/geometry/faces_sha256"),
            format!(
                "operation {}'s faces count in another file than part `{part}`'s; choose them \
                 again",
                op.id
            ),
        ));
    }
    if job
        .setups
        .get(setup)
        .is_some_and(|s| s.instances_of(part).nth(1).is_some())
    {
        return Err(Error::new(
            code::UNSUPPORTED,
            select,
            format!(
                "part `{part}` has several instances in this setup; a thread on faces over \
                 several instances is not defined"
            ),
        ));
    }
    let mesh = solid.mesh;
    let triangles = mesh.triangle_count();
    // Each entry's triangles, and a key naming what it names (a face or a smooth surface).
    let mut lists: Vec<Vec<usize>> = Vec::with_capacity(entries.len());
    let mut seen: std::collections::BTreeMap<(bool, usize), usize> =
        std::collections::BTreeMap::new();
    let mut planar = None;
    for (i, &entry) in entries.iter().enumerate() {
        let e = usize::try_from(entry).unwrap_or(usize::MAX);
        let named: Option<((bool, usize), Vec<usize>)> = match solid.faces {
            crate::faces::PartFaces::Step { face_runs, .. } => {
                let start: usize = face_runs.iter().take(e).sum();
                face_runs
                    .get(e)
                    .filter(|_| face_runs.iter().sum::<usize>() == triangles)
                    .map(|&n| ((false, e), (start..start.saturating_add(n)).collect()))
            }
            crate::faces::PartFaces::Mesh(m) => {
                let p = planar.get_or_insert_with(|| pathcraft_mesh::planar::planar_faces(m));
                match (p.surface_of(e), p.of_triangle.get(e).copied().flatten()) {
                    (Some(s), _) => p.surfaces.get(s).map(|t| ((true, s), t.clone())),
                    (None, Some(f)) => p.faces.get(f).map(|pf| ((false, f), pf.triangles.clone())),
                    (None, None) => None,
                }
            }
        };
        let Some((key, tris)) = named else {
            return Err(invalid(
                format!("{select}/{i}"),
                format!(
                    "operation {} selects {entry}, which names no face of part `{part}`",
                    op.id
                ),
            ));
        };
        if let Some(&before) = seen.get(&key) {
            return Err(invalid(
                format!("{select}/{i}"),
                format!("entry {i} names the face or surface entry {before} already names"),
            ));
        }
        seen.insert(key, i);
        lists.push(tris);
    }
    let refs: Vec<&[usize]> = lists.iter().map(Vec::as_slice).collect();
    let cyl = pathcraft_mesh::cylinder::fit(mesh, &refs).map_err(|e| {
        invalid(
            select.clone(),
            format!(
                "the faces operation {} selects are not one cylinder: {e}",
                op.id
            ),
        )
    })?;
    let axis = cyl.axis.get();
    if axis.z < pathcraft_geom::m::cos(ANGLE_TOL) {
        return Err(Error::new(
            code::UNSUPPORTED_AXIS_MODE,
            select,
            format!(
                "the faces lie on a cylinder about ({}, {}, {}); a thread is derived about +Z \
                 only",
                axis.x, axis.y, axis.z
            ),
        ));
    }
    let wrong = match (cyl.side, t.side) {
        (CylinderSide::Hole, ThreadSide::External) => Some("a hole, which takes no external"),
        (CylinderSide::Boss, ThreadSide::Internal) => Some("a boss, which takes no internal"),
        _ => None,
    };
    if let Some(w) = wrong {
        return Err(invalid(
            format!("{at}/kind/thread/side"),
            format!("the selected faces are {w} thread"),
        ));
    }
    let lo = cyl.base.z;
    let hi = lo + cyl.length * axis.z;
    let mut heights = [lo, hi];
    for (k, (name, v)) in [("bottom", op.heights.bottom), ("top", op.heights.top)]
        .into_iter()
        .enumerate()
    {
        if let Some(z) = finite(v, at, name)? {
            if z < lo - RADIAL_TOL || z > hi + RADIAL_TOL {
                return Err(invalid(
                    format!("{at}/heights/{name}"),
                    format!(
                        "heights.{name} {z} lies outside the selected faces, which run from {lo} \
                         to {hi} along the thread's axis"
                    ),
                ));
            }
            if let Some(h) = heights.get_mut(k) {
                *h = z;
            }
        }
    }
    let [bottom, top] = heights;
    if bottom >= top {
        return Err(invalid(
            format!("{at}/heights/bottom"),
            format!("the thread's bottom {bottom} is not below its top {top}"),
        ));
    }
    Ok(OnFaces {
        centre: pathcraft_geom::Vec2::new(cyl.base.x, cyl.base.y),
        diameter: cyl.diameter,
        bottom,
        top,
    })
}

/// A height of the operation, refused when it is given but not finite.
fn finite(v: Option<f64>, at: &str, name: &str) -> Result<Option<f64>, Error> {
    match v {
        Some(x) if !x.is_finite() => Err(Error::new(
            code::INVALID_VALUE,
            format!("{at}/heights/{name}"),
            format!("heights.{name} must be finite"),
        )),
        v => Ok(v),
    }
}

/// `c₀`, the lowest tooth's centre plane above the tip, from the thread mill's raw fields
/// (module docs).
fn lowest_tooth_centre(job: &Job, op: &pathcraft_job::Operation, at: &str) -> Result<f64, Error> {
    let tool_at = format!("{at}/tool");
    let t = job.tools.iter().find(|t| t.id == op.tool).ok_or_else(|| {
        Error::new(
            code::UNKNOWN_REFERENCE,
            tool_at.clone(),
            format!("no tool `{}`", op.tool),
        )
    })?;
    let bad = |why: String| Error::new(code::INVALID_VALUE, tool_at.clone(), why);
    let Cutter::ThreadMill {
        d,
        form_angle,
        crest_flat,
        crest_r,
        neck_d,
        ..
    } = t.tool.cutter
    else {
        return Err(bad(format!(
            "tool `{}`: a thread is cut with a thread mill",
            op.tool
        )));
    };
    if t.tool.measured_d.is_some() {
        return Err(bad(format!(
            "tool `{}`: a thread mill's teeth are ground to their form, and a measured \
             diameter does not say where they lie",
            op.tool
        )));
    }
    let (big_r, neck_r) = (0.5 * d, 0.5 * neck_d);
    if !(big_r.is_finite() && neck_r.is_finite() && 0.0 < neck_r && neck_r < big_r) {
        return Err(bad(format!(
            "tool `{}`: a thread mill needs 0 < neck_d < d, has {neck_d} and {d}",
            op.tool
        )));
    }
    if !(form_angle.is_finite() && form_angle > 0.0 && form_angle < 180.0) {
        return Err(bad(format!(
            "tool `{}`: a form angle of {form_angle}° is no tooth",
            op.tool
        )));
    }
    let half = 0.5 * form_angle.to_radians();
    let tan = m::tan(half);
    let e = match (crest_flat, crest_r) {
        (Some(w), None) if w.is_finite() && w >= 0.0 => 0.5 * w,
        (None, Some(rc)) if rc.is_finite() && rc > 0.0 => rc * (1.0 / m::cos(half) - tan),
        _ => {
            return Err(bad(format!(
                "tool `{}`: a thread mill's crest is either flat (`crest_flat` at least 0) or \
                 rounded (`crest_r` above 0)",
                op.tool
            )));
        }
    };
    let c0 = e + (big_r - neck_r) * tan;
    if c0.is_finite() {
        Ok(c0)
    } else {
        Err(bad(format!(
            "tool `{}`: its tooth's height is not finite",
            op.tool
        )))
    }
}

#[cfg(test)]
mod tests;
