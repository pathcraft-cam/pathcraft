//! A profile on a 3D part (M2j.5): its contours from the part's picked walls, or from the
//! part's silhouette for `select: all` (D134), with the side and the bottom the faces give
//! (D132).
//!
//! Source: the picked walls' closed loops and the part's material beside them
//! (`strategy::picked`), the silhouette as nesting's outline without growing
//! (`strategy::outline`), and the even-odd reading of closed curves as regions
//! (`geom::regions_from_loops`), as a drawing's curves are read.
//!
//! **Contours.** The wall loops, projected along the tool axis, are read as a drawing's closed
//! curves: their even-odd regions are what the profile runs round, outside or inside, as on a
//! drawing, tabs included. That is the reading the verification reference rebuilds the tabs
//! from (`reference::tabs`, D36). A picked face that is no wall is refused, naming it; walls
//! that do not close round the part are `strategy::picked`'s error naming their ends.
//!
//! **Side.** A loop's walls face away from the material, so each loop gives the side its tool
//! runs on: round material (the tool outside) or round a cavity (inside). Read with the loop's
//! nesting, that is the profile's side: an outer loop round material, and the loops of the
//! cavities inside it, are `outside`; an outer loop round a cavity, and the islands in it, are
//! `inside`. The silhouette is `outside`. A `side` other than the faces' is a `faces_differ`
//! warning naming the faces' side, and the profile runs with the operation's (D132), unless
//! that puts the tool on the part: for walls the material check below refuses it, naming both
//! sides; on the silhouette, any side but `outside` cuts into the part and is an error.
//!
//! **Bottom.** The walls' lowest point, or the part's for the silhouette, is the profile's
//! bottom when `heights.bottom` is unset. A bottom set above it leaves the walls' foot uncut:
//! a `faces_differ` warning naming the walls' lowest point, and the profile runs with the
//! operation's bottom (D132). A bottom below it is a cut through the part's underside.
//!
//! **Material beside the walls.** Part material standing above the profile's bottom on the
//! tool's side of a loop, within the tool's reach (an overhang above the outline, a flange
//! below a cut through it, a floor of a blind cavity), would be cut: an error with its place
//! (`Picked::material_over`), never a cut into the part.

use crate::Context;
use crate::Diagnostic;
use crate::Severity;
use crate::StrategyError;
use crate::code;
use crate::outline;
use crate::picked;
use crate::picked::FaceKind;
use crate::picked::Picked;
use crate::picked::ToolSide;
use crate::picked::WallLoop;
use crate::planar::loops_failure;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Profile;
use pathcraft_job::ProfileSide;
use pathcraft_job::Selection;
use pathcraft_mesh::Bvh;

/// How many faces a message names before it counts the rest.
const NAMED: usize = 8;

/// A profile's contours read from its 3D part.
pub(crate) struct FromPart<'a> {
    /// The regions the profile runs round, as a drawing's `regions` would be.
    pub regions: Vec<Region>,
    /// The bottom the faces give: the walls' or the part's lowest point.
    pub bottom: f64,
    /// The picked walls and their loops, each with its nesting depth (none for the silhouette).
    walls: Option<(Picked<'a>, Vec<(WallLoop, usize)>)>,
    /// Whether the contours are the part's silhouette.
    pub silhouette: bool,
}

/// The contours of `p` from its 3D part, or `None` for a drawing (or no part), which is read as
/// before. Errors: a picked face that is no wall, walls that do not close, a tool axis other
/// than +Z, and the outline's errors for the silhouette.
pub(crate) fn read<'a>(
    p: &Profile,
    ctx: &'a Context,
) -> Result<Option<FromPart<'a>>, StrategyError> {
    let op = ctx.op_pointer.as_str();
    if ctx.planar.is_some() {
        return Ok(None);
    }
    let Some(mesh) = ctx.solid.as_deref() else {
        return Ok(None);
    };
    match &ctx.select {
        Selection::Faces(_) => {
            let picked = picked::read(ctx)?;
            if let Some((i, _)) = picked.refused(|k| *k == FaceKind::Wall) {
                return Err(picked.refuse(
                    i,
                    "a profile runs along walls, parallel to the tool axis; pick the walls of the \
                     outline",
                ));
            }
            let loops = picked.wall_loops()?;
            if loops.is_empty() {
                return Err(StrategyError::new(
                    code::NOTHING_TO_CUT,
                    format!("{op}/geometry/select"),
                    "the picked walls close no loop",
                ));
            }
            let paths: Vec<Polyline> = loops.iter().map(|l| l.path.clone()).collect();
            let idx: Vec<usize> = (0..paths.len()).collect();
            let regions = regions_from_loops(&paths)
                .map_err(|e| loops_failure(e, &idx, &paths, format!("{op}/geometry")))?;
            let bottom = loops.iter().map(|l| l.low).fold(f64::INFINITY, f64::min);
            let nested = loops
                .iter()
                .enumerate()
                .map(|(k, l)| (l.clone(), depth(&paths, k)))
                .collect();
            Ok(Some(FromPart {
                regions,
                bottom,
                walls: Some((picked, nested)),
                silhouette: false,
            }))
        }
        Selection::All => {
            if p.tabs.is_some() {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{op}/kind/profile/tabs"),
                    "tabs on a 3D part's silhouette (`select: all`) are not verified yet (the \
                     verification reads them from M2j.18 on); pick the part's walls (`faces`) \
                     for a profile with tabs",
                ));
            }
            let axis = crate::fixed_axis(&ctx.tool_axis, op)?;
            let o = outline::outline(
                outline::Part::Mesh(mesh),
                &outline::Params {
                    axis,
                    grow: 0.0,
                    limits: outline::Limits::default(),
                },
                &ctx.cancel,
                &format!("{op}/geometry/part"),
            )?;
            Ok(Some(FromPart {
                regions: o.regions,
                bottom: mesh.bbox().min.z,
                walls: None,
                silhouette: true,
            }))
        }
        // A drawing's selections; the job refuses them on a 3D part, and the drawing's reading
        // says what is missing.
        _ => Ok(None),
    }
}

/// How many of `paths` other than `k` hold loop `k`.
fn depth(paths: &[Polyline], k: usize) -> usize {
    let Some(at) = paths.get(k).and_then(|p| p.vertices().first()).map(|v| v.p) else {
        return 0;
    };
    paths
        .iter()
        .enumerate()
        .filter(|&(j, p)| j != k && p.contains(at))
        .count()
}

/// The profile's side that `tool` (the side a loop's tool runs on) means at nesting `depth`.
fn side_of(tool: ToolSide, depth: usize) -> ProfileSide {
    if (tool == ToolSide::Outside) == depth.is_multiple_of(2) {
        ProfileSide::Outside
    } else {
        ProfileSide::Inside
    }
}

/// The side a loop's tool runs on for the profile's `side` at nesting `depth`; both for `on`.
fn tool_sides(side: ProfileSide, depth: usize) -> &'static [ToolSide] {
    let even = depth.is_multiple_of(2);
    match (side, even) {
        (ProfileSide::Outside, true) | (ProfileSide::Inside, false) => &[ToolSide::Outside],
        (ProfileSide::Outside, false) | (ProfileSide::Inside, true) => &[ToolSide::Inside],
        (ProfileSide::On, _) => &[ToolSide::Outside, ToolSide::Inside],
    }
}

fn side_name(s: ProfileSide) -> &'static str {
    match s {
        ProfileSide::Outside => "outside",
        ProfileSide::Inside => "inside",
        ProfileSide::On => "on",
    }
}

fn mm(v: f64) -> String {
    format!("{} mm", plain(v))
}

/// A length to the micrometre, without a negative zero.
fn plain(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    format!("{}", if r == 0.0 { 0.0 } else { r })
}

impl FromPart<'_> {
    /// The faces' named entries of loop `l`.
    fn faces(&self, l: &WallLoop) -> String {
        let Some((picked, _)) = &self.walls else {
            return String::new();
        };
        let list: Vec<String> = l
            .faces
            .iter()
            .filter_map(|&i| picked.faces.get(i))
            .map(|f| f.entry.to_string())
            .take(NAMED)
            .collect();
        let more = l.faces.len().saturating_sub(list.len());
        let mut s = match list.as_slice() {
            [one] => format!("face {one}"),
            [rest @ .., last] => format!("faces {} and {last}", rest.join(", ")),
            [] => "no face".to_owned(),
        };
        if more > 0 {
            s.push_str(&format!(" and {more} more"));
        }
        s
    }

    /// The `faces_differ` warnings of the operation's `side` and `bottom` (with its allowance
    /// left out: the user's value) against the faces' (D132).
    pub fn differences(&self, p: &Profile, bottom: Option<f64>, op: &str) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let warn = |field: &str, message: String| Diagnostic {
            severity: Severity::Warning,
            code: code::FACES_DIFFER,
            pointer: format!("{op}{field}"),
            message,
        };
        let user = side_name(p.side);
        match &self.walls {
            None => {
                if p.side != ProfileSide::Outside {
                    out.push(warn(
                        "/kind/profile/side",
                        format!(
                            "the part's silhouette gives the side `outside`; the profile runs \
                             `{user}` as the operation says"
                        ),
                    ));
                }
            }
            Some((_, loops)) => {
                for (l, d) in loops {
                    let faces = side_of(l.side, *d);
                    if faces != p.side {
                        out.push(warn(
                            "/kind/profile/side",
                            format!(
                                "the picked walls ({}) give the side `{}`; the profile runs \
                                 `{user}` there as the operation says",
                                self.faces(l),
                                side_name(faces)
                            ),
                        ));
                    }
                }
            }
        }
        if let Some(b) = bottom
            && b > self.bottom + picked::FLAT_TOL
        {
            let what = if self.silhouette {
                "the part's lowest point"
            } else {
                "the picked walls' lowest point"
            };
            out.push(warn(
                "/heights/bottom",
                format!(
                    "{what} is at {}; the profile stops at the operation's bottom {}, leaving \
                     the walls' lowest {} uncut",
                    mm(self.bottom),
                    mm(b),
                    mm(b - self.bottom)
                ),
            ));
        }
        out
    }

    /// The error for part material on the tool's side of a picked wall loop, within `reach`
    /// (mm) of it, above `bottom`, where the tool would cut it. The silhouette has no material
    /// outside it and only material inside: any side but `outside` is an error.
    pub fn check_beside(
        &self,
        side: ProfileSide,
        bottom: f64,
        reach: f64,
        ctx: &Context,
    ) -> Result<(), StrategyError> {
        let op = ctx.op_pointer.as_str();
        let Some((picked, loops)) = &self.walls else {
            // The silhouette is the part's outline: inside it, or on it, is the part.
            if side != ProfileSide::Outside {
                return Err(StrategyError::new(
                    code::INVALID_VALUE,
                    format!("{op}/kind/profile/side"),
                    format!(
                        "the part's silhouette gives the side `outside`; a profile `{}` it \
                         would cut into the part",
                        side_name(side)
                    ),
                ));
            }
            return Ok(());
        };
        let Some(mesh) = ctx.solid.as_deref() else {
            return Ok(());
        };
        let bvh = Bvh::new(mesh).map_err(|e| {
            StrategyError::new(e.code(), format!("{op}/geometry/part"), e.to_string())
        })?;
        for (l, d) in loops {
            for &tool in tool_sides(side, *d) {
                let mut beside = l.clone();
                beside.side = tool;
                let region = picked.tool_side(&beside, reach)?;
                if let Some(at) = picked.material_over(&bvh, &region, bottom)? {
                    // A side other than the walls' puts the tool on the part: say so (D132).
                    let faces = side_of(l.side, *d);
                    let why = if faces == side {
                        String::new()
                    } else {
                        format!(
                            "; the picked walls give the side `{}`, the operation says `{}`",
                            side_name(faces),
                            side_name(side)
                        )
                    };
                    return Err(StrategyError::new(
                        code::INVALID_VALUE,
                        format!("{op}/geometry/select"),
                        format!(
                            "the part stands at {} {} the picked walls ({}), above the \
                             profile's bottom {}: the tool running {} them would cut into \
                             it{why}",
                            place(at),
                            if tool == ToolSide::Outside {
                                "outside"
                            } else {
                                "inside"
                            },
                            self.faces(l),
                            mm(bottom),
                            if tool == ToolSide::Outside {
                                "outside"
                            } else {
                                "inside"
                            },
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn place(p: Vec2) -> String {
    format!("({}, {})", plain(p.x), plain(p.y))
}
