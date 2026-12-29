//! A setup's in-process material: the stock after the operations before the current one, for
//! the strategies that cut into what is left (adaptive clearing, rest machining).
//!
//! Source: the swept volume of a cutter as the union of its positions along the path, and its
//! sections as the Minkowski sums of the path with the tool's cross-sections (J. Serra, "Image
//! Analysis and Mathematical Morphology", Academic Press 1982, ch. II, dilation). A cutter whose
//! tip is at height zt removes, at height z ≥ zt, the disc of radius ρ(z − zt) around its axis,
//! where ρ(h) is the inverse of the lower-envelope profile (`swept_radius`), and everything above
//! that envelope within its radius. The two views are a section of the remaining stock at a
//! height (`section`, planar regions) and a heightfield over the stock (`heightfield`, the Z-map
//! of B. K. Choi, R. B. Jerard, "Sculptured Surface Machining", Kluwer 1998, the chapter on
//! cutting simulation, after R. O. Anderson, "Detecting and eliminating collisions in NC
//! machining", Computer-Aided Design 10(4), 1978).
//!
//! **Conservative by construction.** Every approximation removes less than the tool did, so
//! the model never holds less material than the stock has (a strategy that trusts it never
//! meets material where it expects air): arcs become chords whose sweep is shrunk by their
//! sagitta, discs become inscribed polygons, a sloped move is split into pieces that each cut
//! with the smallest radius or the highest envelope along them. Only the strategies' cutting
//! chains count; the entries, leads and links that linking adds cut more, never less. Each view
//! states how far it may lie above the true material (its tolerance).
//!
//! The model is built lazily: [`InProcess`] holds the stock and the earlier cuts (shared, not
//! copied), and each view computes on demand. Round stock (D117, [`Round`]) is a cylinder whose
//! axis lies across the tool axis, inside the stock box: a section at a height is the rectangle
//! the plane cuts from it, and the heightfield starts from its round top (exact at each cell's
//! centre, as the box's flat top). Nothing below the tool axis +Z is implemented: a
//! cut or a query along any other axis is `unsupported_axis_mode` (golden rule 7).

mod carried;
#[cfg(test)]
mod carried_tests;
mod heightfield;
mod section;
#[cfg(test)]
mod tests;
mod union;

pub use carried::Carried;
pub use carried::JointAxis;
pub use carried::Position;
pub use carried::Slices;
pub use heightfield::Above;
pub use heightfield::Heightfield;

use crate::Bend;
use crate::Chain;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use pathcraft_geom::Aabb2;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Region;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_tool::Tool;
use std::sync::Arc;

/// One earlier operation's cut: its cutting chains and the tool that cut them.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    /// JSON pointer of the operation that cut (the location of its errors).
    pub op_pointer: String,
    pub tool: Tool,
    pub toolpath: Toolpath,
}

/// Round stock (D117) in the frame the material is read in: a cylinder about `axis` through
/// `center`, `radius` and `length` (mm), its axis across the tool axis +Z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Round {
    pub center: Vec3,
    pub axis: UnitVec3,
    pub radius: f64,
    pub length: f64,
}

impl Round {
    /// The half-width of the section at height `z` across the axis; `None` above or below it,
    /// and on the planes that only touch it (no area).
    fn half_width(&self, z: f64) -> Option<f64> {
        let dz = z - self.center.z;
        let w2 = self.radius * self.radius - dz * dz;
        (w2 > 0.0).then(|| w2.sqrt())
    }

    /// The axis's direction in the plane and the direction across it (both unit).
    fn plane_axes(&self) -> (Vec2, Vec2) {
        let a = self.axis.get().xy();
        let a = a * (1.0 / a.length());
        (a, Vec2::new(-a.y, a.x))
    }

    /// The section at height `z`: the rectangle the plane cuts from the cylinder, its corners
    /// counter-clockwise; `None` where the plane misses it.
    pub(crate) fn section(&self, z: f64) -> Option<[Vec2; 4]> {
        let w = self.half_width(z)?;
        let (a, n) = self.plane_axes();
        let (c, h) = (self.center.xy(), self.length / 2.0);
        Some([
            c - a * h - n * w,
            c + a * h - n * w,
            c + a * h + n * w,
            c - a * h + n * w,
        ])
    }

    /// The top of the cylinder above `p`; `None` where it is not above `p`.
    pub(crate) fn top_at(&self, p: Vec2) -> Option<f64> {
        let (a, n) = self.plane_axes();
        let d = p - self.center.xy();
        let (along, across) = (d.dot(a), d.dot(n));
        if along.abs() > self.length / 2.0 || across.abs() > self.radius {
            return None;
        }
        Some(
            self.center.z
                + (self.radius * self.radius - across * across)
                    .max(0.0)
                    .sqrt(),
        )
    }
}

/// The material of a setup before one operation: the stock box (or the round stock in it)
/// minus everything the enabled operations before it in the setup cut, in order (architecture
/// §3, strategy input).
#[derive(Debug, Clone, PartialEq)]
pub struct InProcess {
    op_pointer: String,
    stock: Aabb3,
    round: Option<Round>,
    cuts: Vec<Arc<Cut>>,
    carried: Option<Arc<Carried>>,
}

impl InProcess {
    /// The material before operation `op_pointer` (the location of a bad query): `stock` (in the
    /// setup's workpiece frame) after `cuts`, in the order they were cut. Nothing is computed
    /// or checked here; the views check the cuts and report a bad one at its operation.
    pub fn new(op_pointer: impl Into<String>, stock: Aabb3, cuts: Vec<Arc<Cut>>) -> Self {
        InProcess {
            op_pointer: op_pointer.into(),
            stock,
            round: None,
            cuts,
            carried: None,
        }
    }

    /// The same material less what the setup's other index positions cut (architecture §12.1,
    /// D174): `carried` holds them, read in this material's frame, and must leave out the
    /// positions in this frame, whose cuts are `cuts`. Both views then start from the stock
    /// less the carried cuts: a heightfield's tops and bounds are at most the carried
    /// material's top over each cell, and a section loses the cells that hold nothing at its
    /// height or above it (material under a gap another position cut counts up to the top
    /// of its column, so sections still only shrink upwards). The carried cuts are taken off within [`Slices::cell`], not within the view's
    /// `tol`, which holds for this frame's own cuts.
    pub fn with_carried(mut self, carried: Arc<Carried>) -> Self {
        self.carried = Some(carried);
        self
    }

    /// The other index positions' cuts, if any are carried.
    pub fn carried(&self) -> Option<&Arc<Carried>> {
        self.carried.as_ref()
    }

    /// Whether anything cut the stock before: a cut in this frame, or a carried one.
    pub fn is_cut(&self) -> bool {
        !self.cuts.is_empty() || self.carried.as_ref().is_some_and(|c| c.is_cut())
    }

    /// The carried material's slices over this stock; `None` when nothing is carried or the
    /// other positions took nothing off.
    fn carried_slices(&self) -> Result<Option<Arc<Slices>>, StrategyError> {
        let Some(c) = &self.carried else {
            return Ok(None);
        };
        let slices = c.slices(&self.op_pointer, self.stock)?;
        Ok((!slices.is_untouched()).then_some(slices))
    }

    /// The same material of round stock `round` (D117), which lies in the stock box.
    pub fn with_round(mut self, round: Round) -> Self {
        self.round = Some(round);
        self
    }

    /// The round stock, if the stock is round.
    pub fn round(&self) -> Option<Round> {
        self.round
    }

    pub fn op_pointer(&self) -> &str {
        &self.op_pointer
    }

    pub fn stock(&self) -> Aabb3 {
        self.stock
    }

    /// The earlier cuts, first cut first.
    pub fn cuts(&self) -> &[Arc<Cut>] {
        &self.cuts
    }

    /// The material's section at height `z` along `axis` (+Z only): the stock outline minus the
    /// area every earlier cut swept at that height (a tip at or below z). Empty outside the
    /// stock's heights. The regions hold the true section and lie within `tol` (mm, at least
    /// [`MIN_TOL`]) of it, see `section` for the bounds.
    pub fn regions_at(
        &self,
        axis: UnitVec3,
        z: f64,
        tol: f64,
    ) -> Result<Vec<Region>, StrategyError> {
        section::regions(self, axis, z, tol, None)
    }

    /// What a level at height `z` has to take when the level above it was at `above` (`None`:
    /// it is the first), for rest machining level by level: [`InProcess::regions_at`] at `z`,
    /// but of the material the other index positions left (D174) only the columns that hold
    /// some between the two levels (above `z` and below `above`, each by more than the
    /// rounding of a height). Material at or above `above` was the upper levels' to take, so
    /// a column that holds some there and none here is left out, where
    /// [`InProcess::regions_at`] counts it. A reader may use the result only to choose where
    /// to cut, never to call a place free of material above it. Without carried material the
    /// two are the same.
    pub fn regions_between(
        &self,
        axis: UnitVec3,
        z: f64,
        above: Option<f64>,
        tol: f64,
    ) -> Result<Vec<Region>, StrategyError> {
        if above.is_some_and(|a| a.is_nan() || a <= z) {
            return Err(self.err(
                code::INVALID_VALUE,
                "",
                format!(
                    "the in-process material between two levels needs the upper one above \
                     {z}, is {above:?}"
                ),
            ));
        }
        section::regions(self, axis, z, tol, Some(section::Layer { above }))
    }

    /// How far (mm) the material the other index positions left may stand proud of the true
    /// material where they cut (about two cells of the carried model, [`Slices::cell`]); 0
    /// when nothing is carried or they took nothing off.
    pub fn carried_skin(&self) -> Result<f64, StrategyError> {
        Ok(self.carried_slices()?.map_or(0.0, |s| 2.0 * s.cell()))
    }

    /// The material as a heightfield along `axis` (+Z only): a grid of cells no larger than
    /// `cell` (mm) over the stock, each holding the top of the material at its centre, never
    /// below the true top and within `tol` (mm, at least [`MIN_TOL`]) above it. A grid of more
    /// than [`MAX_CELLS`] cells is `too_large`.
    pub fn heightfield(
        &self,
        axis: UnitVec3,
        cell: f64,
        tol: f64,
    ) -> Result<Heightfield, StrategyError> {
        heightfield::build(self, axis, cell, tol, false)
    }

    /// The material as a heightfield, as [`InProcess::heightfield`], that also holds a bound
    /// per cell: a height no material anywhere in the cell passes ([`Heightfield::bound`],
    /// [`Heightfield::bound_in_disc`]), for the height a rapid must stay above.
    pub fn heightfield_bounded(
        &self,
        axis: UnitVec3,
        cell: f64,
        tol: f64,
    ) -> Result<Heightfield, StrategyError> {
        heightfield::build(self, axis, cell, tol, true)
    }

    fn err(&self, code: &'static str, at: &str, message: String) -> StrategyError {
        StrategyError::new(code, format!("{}{at}", self.op_pointer), message)
    }

    /// `unsupported_axis_mode` at the operation's tool axis unless `axis` is +Z.
    fn check_axis(&self, axis: UnitVec3) -> Result<(), StrategyError> {
        if axis == UnitVec3::Z {
            return Ok(());
        }
        Err(self.err(
            code::UNSUPPORTED_AXIS_MODE,
            "/tool_axis",
            format!(
                "the in-process material is implemented along the tool axis +Z only, not {:?}",
                axis.get()
            ),
        ))
    }

    fn check_tol(&self, what: &str, tol: f64) -> Result<(), StrategyError> {
        if tol.is_finite() && (MIN_TOL..=MAX_TOL).contains(&tol) {
            return Ok(());
        }
        Err(self.err(
            code::INVALID_VALUE,
            "",
            format!(
                "the in-process material's {what} must lie between {MIN_TOL} and {MAX_TOL} mm, \
                 is {tol}"
            ),
        ))
    }

    /// `unsupported` at the cut's tool when an earlier cut was made with a cutter whose section
    /// narrows above its lower envelope (the thread mill, `Cutter::is_undercut`): both views
    /// remove everything above the envelope within the radius, which would call the material
    /// above its teeth cut where its neck never reached.
    fn check_cuts(&self) -> Result<(), StrategyError> {
        for cut in &self.cuts {
            if cut.tool.cutter.is_undercut() {
                return Err(StrategyError::new(
                    code::UNSUPPORTED,
                    format!("{}/tool", cut.op_pointer),
                    format!(
                        "the in-process material does not model a {} (cutter kind `{}`): its \
                         teeth are wider than its neck, so it does not cut everything above \
                         them",
                        cut.tool.cutter.kind_name(),
                        cut.tool.cutter.kind()
                    ),
                ));
            }
        }
        Ok(())
    }

    fn check_stock(&self) -> Result<(), StrategyError> {
        let s = self.stock;
        let ok = s.min.is_finite()
            && s.max.is_finite()
            && s.min.x < s.max.x
            && s.min.y < s.max.y
            && s.min.z < s.max.z;
        if !ok {
            return Err(self.err(
                code::INVALID_VALUE,
                "",
                format!(
                    "the in-process material needs a finite stock box with min below max, is \
                     {:?} to {:?}",
                    s.min, s.max
                ),
            ));
        }
        if let Some(r) = self.round {
            if !(r.center.is_finite()
                && r.radius.is_finite()
                && r.radius > 0.0
                && r.length.is_finite()
                && r.length > 0.0)
            {
                return Err(self.err(
                    code::INVALID_VALUE,
                    "",
                    format!("the round stock needs a finite centre, radius and length, is {r:?}"),
                ));
            }
            if r.axis.get().z.abs() > 1e-9 {
                return Err(self.err(
                    code::UNSUPPORTED_AXIS_MODE,
                    "",
                    "the in-process material of round stock is implemented for an axis across \
                     the tool axis only"
                        .to_owned(),
                ));
            }
        }
        Ok(())
    }
}

/// The smallest and largest tolerance (mm) a view takes. The smallest stays well above the
/// pinch of the planar arrangement (1e-4 mm, `zlevel::material`).
pub const MIN_TOL: f64 = 1e-3;
pub const MAX_TOL: f64 = 10.0;
/// The most cells a heightfield has (8 bytes each).
pub const MAX_CELLS: usize = 4_000_000;
/// The most pieces one move is split into (a sloped move, by its height range over the
/// tolerance), and the most chords of one arc.
const MAX_PIECES: usize = 1 << 16;

/// The radius of `tool`'s cross-section at height `h` above its tip: the largest ρ up to the
/// cutting radius whose profile height is at most `h` (bisection on the monotone profile, never
/// above the true radius); `None` below the tip or for a tool without a finite radius, and for
/// a thread mill, whose section is not that inverse (`Cutter::is_undercut`).
pub fn swept_radius(tool: &Tool, h: f64) -> Option<f64> {
    let big_r = tool.effective_diameter() / 2.0;
    if !(h >= 0.0 && big_r.is_finite() && big_r > 0.0) || tool.cutter.is_undercut() {
        return None;
    }
    let fits = |rho: f64| tool.profile(rho).is_some_and(|z| z <= h);
    if fits(big_r) {
        return Some(big_r);
    }
    let (mut lo, mut hi) = (0.0, big_r);
    for _ in 0..64 {
        let mid = 0.5 * (lo + hi);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// One move of a chain in the plane normal to +Z, the tip's height linear along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Path {
    Line {
        a: Vec3,
        b: Vec3,
    },
    Arc {
        a: Vec3,
        b: Vec3,
        c: Vec2,
        r: f64,
        /// The angle of `a` around `c`.
        a0: f64,
        /// Signed sweep (counter-clockwise positive), |sweep| < 2π.
        sweep: f64,
    },
}

impl Path {
    fn ends(&self) -> (Vec3, Vec3) {
        match *self {
            Path::Line { a, b } | Path::Arc { a, b, .. } => (a, b),
        }
    }

    pub(crate) fn zmin(&self) -> f64 {
        let (a, b) = self.ends();
        a.z.min(b.z)
    }

    pub(crate) fn zmax(&self) -> f64 {
        let (a, b) = self.ends();
        a.z.max(b.z)
    }

    /// The point at parameter `t` in [0, 1] (the ends exactly at 0 and 1).
    pub(crate) fn at(&self, t: f64) -> Vec3 {
        let (a, b) = self.ends();
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        let z = a.z + (b.z - a.z) * t;
        match *self {
            Path::Line { .. } => {
                let p = a.xy() + (b.xy() - a.xy()) * t;
                Vec3::new(p.x, p.y, z)
            }
            Path::Arc {
                c, r, a0, sweep, ..
            } => {
                let ang = a0 + sweep * t;
                Vec3::new(c.x + r * m::cos(ang), c.y + r * m::sin(ang), z)
            }
        }
    }

    /// The piece between parameters `t0 ≤ t1`.
    pub(crate) fn sub(&self, t0: f64, t1: f64) -> Path {
        let (a, b) = (self.at(t0), self.at(t1));
        match *self {
            Path::Line { .. } => Path::Line { a, b },
            Path::Arc {
                c, r, a0, sweep, ..
            } => Path::Arc {
                a,
                b,
                c,
                r,
                a0: a0 + sweep * t0,
                sweep: sweep * (t1 - t0),
            },
        }
    }

    /// The part with the tip at or below `z`, `None` when all of it is above.
    pub(crate) fn below(&self, z: f64) -> Option<Path> {
        let (a, b) = self.ends();
        match (a.z <= z, b.z <= z) {
            (true, true) => Some(*self),
            (false, false) => None,
            // One end above, one at or below: the heights differ.
            (true, false) => Some(self.sub(0.0, (z - a.z) / (b.z - a.z))),
            (false, true) => Some(self.sub((z - a.z) / (b.z - a.z), 1.0)),
        }
    }

    /// The bounding box of the move in the plane.
    pub(crate) fn bbox(&self) -> Aabb2 {
        let (a, b) = self.ends();
        let mut bb = Aabb2 {
            min: a.xy().min(b.xy()),
            max: a.xy().max(b.xy()),
        };
        if let Path::Arc {
            c, r, a0, sweep, ..
        } = *self
        {
            // The circle's extremes at the quarter turns the sweep passes.
            for (k, dir) in [
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0),
                Vec2::new(0.0, -1.0),
            ]
            .into_iter()
            .enumerate()
            {
                let ang = k as f64 * m::PI / 2.0;
                if passes(a0, sweep, ang) {
                    bb.add(c + dir * r);
                }
            }
        }
        bb
    }

    /// The parameter of the point of the move nearest `p` in the plane, and its distance;
    /// among equally near points (the centre of an arc, a move along the axis) the lowest.
    pub(crate) fn closest(&self, p: Vec2) -> (f64, f64) {
        let (a, b) = self.ends();
        let low = if a.z <= b.z { 0.0 } else { 1.0 };
        match *self {
            Path::Line { .. } => {
                let d = b.xy() - a.xy();
                let l2 = d.dot(d);
                if l2 <= 1e-18 {
                    return (low, (p - a.xy()).length());
                }
                let t = ((p - a.xy()).dot(d) / l2).clamp(0.0, 1.0);
                (t, (p - (a.xy() + d * t)).length())
            }
            Path::Arc {
                c, r, a0, sweep, ..
            } => {
                let q = p - c;
                let dq = q.length();
                if dq <= 1e-12 {
                    return (low, r);
                }
                let turn = sweep.abs();
                let phi = m::atan2(q.y, q.x);
                let delta = if sweep >= 0.0 { phi - a0 } else { a0 - phi }.rem_euclid(2.0 * m::PI);
                if turn > 0.0 && delta <= turn {
                    return (delta / turn, (dq - r).abs());
                }
                let (da, db) = ((p - a.xy()).length(), (p - b.xy()).length());
                if da < db || (da == db && low == 0.0) {
                    (0.0, da)
                } else {
                    (1.0, db)
                }
            }
        }
    }
}

/// Whether the arc from angle `a0` with signed sweep `sweep` passes angle `ang`.
fn passes(a0: f64, sweep: f64, ang: f64) -> bool {
    let delta = if sweep >= 0.0 { ang - a0 } else { a0 - ang }.rem_euclid(2.0 * m::PI);
    delta <= sweep.abs()
}

/// The moves of `chain` (a chain of one point is the plunge at it, a move of no length).
fn chain_paths(chain: &Chain) -> Vec<Path> {
    let pts = &chain.points;
    if let [only] = pts.as_slice() {
        return vec![Path::Line { a: *only, b: *only }];
    }
    let mut out = Vec::with_capacity(pts.len().saturating_sub(1));
    for (k, w) in pts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let path = match chain.bend(k) {
            Bend::Straight => Path::Line { a, b },
            Bend::Arc { center, ccw } => {
                let c = center.xy();
                let r = (a.xy() - c).length();
                if r <= 1e-9 || (b.xy() - a.xy()).length() <= 1e-9 {
                    Path::Line { a, b }
                } else {
                    let a0 = m::atan2(a.y - c.y, a.x - c.x);
                    let a1 = m::atan2(b.y - c.y, b.x - c.x);
                    let sweep = if ccw {
                        (a1 - a0).rem_euclid(2.0 * m::PI)
                    } else {
                        -(a0 - a1).rem_euclid(2.0 * m::PI)
                    };
                    Path::Arc {
                        a,
                        b,
                        c,
                        r,
                        a0,
                        sweep,
                    }
                }
            }
        };
        out.push(path);
    }
    out
}

/// The cut's tool radius and moves, or the error at its operation: a tool axis other than +Z,
/// a point or arc centre that is not a finite number, bends that do not fit the points, a tool
/// without a finite cutting radius.
fn cut_paths(cut: &Cut) -> Result<(f64, Vec<Path>), StrategyError> {
    let op = cut.op_pointer.as_str();
    if cut.toolpath.axis != UnitVec3::Z {
        return Err(StrategyError::new(
            code::UNSUPPORTED_AXIS_MODE,
            format!("{op}/tool_axis"),
            format!(
                "the in-process material is implemented along the tool axis +Z only; this \
                 operation cut along {:?}",
                cut.toolpath.axis.get()
            ),
        ));
    }
    let big_r = cut.tool.effective_diameter() / 2.0;
    if !(big_r.is_finite() && big_r > 0.0) {
        return Err(StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/tool"),
            format!("the in-process material needs a finite tool radius, is {big_r}"),
        ));
    }
    let mut out = Vec::new();
    for (i, chain) in cut.toolpath.chains.iter().enumerate() {
        let bad = |what: &str| {
            StrategyError::new(
                code::INVALID_VALUE,
                op,
                format!("the in-process material: chain {i} of this operation {what}"),
            )
        };
        if chain.points.is_empty() {
            continue;
        }
        if !chain.bends_fit() {
            return Err(bad("has bends that do not fit its points"));
        }
        if chain.points.iter().any(|p| !p.is_finite()) {
            return Err(bad("has a point that is not a finite number"));
        }
        let centre_ok = chain.bends.iter().all(|b| match b {
            Bend::Straight => true,
            Bend::Arc { center, .. } => center.is_finite(),
        });
        if !centre_ok {
            return Err(bad("has an arc centre that is not a finite number"));
        }
        out.extend(chain_paths(chain));
    }
    Ok((big_r, out))
}
