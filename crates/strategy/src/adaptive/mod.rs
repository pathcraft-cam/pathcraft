//! Adaptive clearing, 2.5D (Stage A): offset pocketing that keeps the tool's radial engagement
//! within a target.
//!
//! Source: the passes are contour-parallel offsets with rounded corners after V. Pateloup, E.
//! Duc, P. Ray, "Corner optimization for pocket machining", International Journal of Machine
//! Tools and Manufacture 44 (2004) 1343–1353 (`rings`); where the engagement along a pass would
//! pass the target, loops are appended after H. S. Choy and K. W. Chan, "A corner-looping based
//! tool path for pocket milling", Computer-Aided Design 35 (2003) 155–166 (`walk`); where a
//! pass would cut at full width (the first pass of a region, a slot, a neck), the loops are the
//! circles of a trochoidal groove after S. Ibaraki, I. Yamaji, A. Matsubara, "On the removal of
//! critical cutting regions by trochoidal grooving", Precision Engineering 34 (2010) 467–473
//! (`walk` says what of it is built); a loop whose circle runs in cleared space for a half
//! turn or more turns back through it (`bow`, with its sources). The engagement is the angle
//! of Choy and Chan and of S.-H. Bae, K. Ko, B. H. Kim, B. K. Choi, "Automatic feedrate
//! adjustment for pocket machining", Computer-Aided Design 35 (2003) 495–500, as `engagement`
//! measures it. This is Stage A of the
//! roadmap's M4 only: the path is an offset path with loops and trochoids added to it; no path
//! is steered by the engagement (Stage B is not built, D21).
//!
//! **Plan of one region at one level.** The material is the level's layer inside the region
//! (the in-process material's section just above the level, else the stock's outline, as
//! `pocket` takes it for feed modulation). The passes (`rings`) are cut from the deepest
//! outwards to the one along the walls; among the curves of one depth the nearest to the tool
//! comes next. The curves of a part too narrow for the smoothing radius come after the pass
//! around that part instead of before it: that pass is the part's first, so it is cut as a
//! trochoidal groove whose circles reach across the part (`walk`), and the narrow curves are
//! then cut only where the groove left something. A pass with nothing to cut is left out. Each
//! pass is followed by the walk
//! (`walk`), which writes a move only after it measured within the limit: the target less
//! [`PLAN_MARGIN_DEG`], which covers what a finer sampling than [`SAMPLE_SPACING`] may find
//! between the samples (where the slopes beside two samples would carry the engagement over
//! the limit between them, the walk samples finer, `walk`).
//!
//! **A region open beside the stock** (`Open`, the levels of `zlevel`: the region's outer
//! boundary is the stock's outline grown, with air outside it) is first cut from the stock's
//! edge inwards, as offset pocketing clears an open face, and the passes above follow on what
//! is left. Its passes there are not the region's offsets but the stock's outline's
//! (`open_passes`): closed curves the stepover apart, the outermost in air beside the stock,
//! each travelled the other way round than the region's outer boundary, so that the material
//! is on the cut side and the walk's loops and leads stay on the cleared side towards the edge.
//! Where the part cuts such a curve, its pieces a tool radius off the zone's edge along the
//! walls are cut, each entered from the tool, from its free start or from its cleared side
//! (`Level::lead_in`); the band along the walls is left to the walls' own passes, which cut it
//! towards the walls. A curve that would cut less than `OPEN_MIN_DEG` of engagement is left
//! out. These leads and links are checked in the zone at a spacing that keeps them within the
//! wall margin (`fine_step`); the region's other leads at a quarter of the tool radius.
//!
//! **Links round the part's walls** (`Level::link`). On such a level the tool goes on from one
//! piece to the next in the same chain where a link costs less than a new chain would
//! (`Open::chain_cost`: the retract and the way back down; the link's moves at feed
//! modulation's highest scale), and likewise wherever the plan would open a chain at a free
//! place (a pass entered at a free place, a walk taken up again). A link leaves where the tool
//! stands or from a little back along the route it has just cut (off the scallops the pieces'
//! ends leave along a wall), goes straight onto a rail, along it either way, and straight on to
//! where the next piece is entered (its free start, or the start of its lead), joining the rail
//! at its point nearest to there or a little along it; or it goes straight there. A rail is a
//! route the tool has cut along to its end on this level, or the pass in air beside the stock.
//! Every move of a link lies in the zone and is measured to engage at most `LINK_DEG`: a link
//! runs where the level has cut or in air beside the stock, never through material. The
//! shortest link that measures so is taken; where none does, the piece gets an entry of its own.
//! (No published algorithm: a short list of such ways, each measured.)
//!
//! **Bridges across a wall's band** (`Level::bridge`). A piece open towards a boss ends on one
//! side of it and the next piece starts on the other: the pieces stop a tool radius off the
//! zone's edge, and the band along the boss's wall between them is left to the region's own
//! passes, so no link runs through it, and the way back along the pieces is longer than a new
//! chain costs. Where no link reaches the next piece, the tool cuts a bridge: straight onto one
//! of the region's passes within two tool radii of it and along that pass in its own direction
//! to its point nearest to where the next piece is entered, round the boss's sides the pieces
//! have cleared. It is cut only where the whole of it measures within the plan's limit on the
//! material as it stands, so it cuts the band a stepover deep where the pieces made it ready and
//! needs no loop; it is work the region's pass would do later, which then runs there in cleared
//! space. A link then goes on from its end, and the next pieces' links run along it as a rail.
//! A bridge changes what the region's passes find after it, so a level that cut one is planned
//! without bridges too and the plan of the smaller `cost` kept.
//!
//! **From pass to pass** the tool goes on in the same chain where it can: a straight move to
//! the start of a lead arc of three tool radii that ends tangent on the next pass (a straight
//! cut's engagement is not passed on such an arc: 2·arccos(1 − a/4R) ≤ arccos(1 − a/R) for a
//! radial depth a up to R), both inside the tool-centre zone, then the pass. The lead ends at
//! the pass's point nearest to the tool, so the link runs back along the tool's own track.
//! Where no such link measures within the limit, the tool goes straight to the nearest point
//! of the pass when that is within two tool diameters and in the zone. Link and lead are walked
//! like the pass, so they too are written only within the limit, with loops where needed.
//! Otherwise the pass gets an entry of its own.
//!
//! **Entries (D71).** A level move that starts where the tool came down reads a full slot,
//! whatever the descent was: after a helix or a ramp the floor under the descent is a wedge that
//! stands all around the tool's last footprint, so the level turn that removes it has material
//! over its whole front half (at an axial depth of a pitch or less, which the engagement angle
//! does not weigh); the test `a_level_move_from_a_single_footprint_reads_a_slot` shows it. So
//! no chain of this strategy asks linking for a ramp or a helix. A pass that needs an entry gets
//! the first of these that applies:
//!
//! 1. A place on the pass where the tool's whole footprint is free of material (outside the
//!    stock, or in a hole an earlier operation left): the chain starts there in air.
//! 2. A free place elsewhere on the region's passes, joined to the pass by a straight move in
//!    the zone, when it is within two tool diameters or the tool cannot plunge. The walk loops
//!    along the move where it runs through material.
//! 3. Two vertical plunges on the pass, [`pair_gap`] apart (a quarter of the pass's length on
//!    a pass shorter than four gaps): each is a chain of one point, which
//!    linking always plunges; a move along the tool axis has no radial engagement. The chain
//!    that follows starts in the second hole (it enters no material) and runs towards the
//!    first, cutting only the two cusps between the holes, 2·arcsin(g/2R) of engagement for a
//!    gap g. Half-way the walk grows its first loops, since at the far end the tool would
//!    stand at the end of a slot again. A tool that cannot plunge and finds no free place is
//!    an error.
//!
//! A pass around the stock's outline (see above) gets, after a free place on it, an entry from
//! beside the stock: the chain starts on the outermost such pass, which runs in air beside the
//! stock, beside the middle of the pass's longest straight move, and leads onto the pass as
//! from the pass before (`Level::beside_stock`). Plunges are then needed only where neither
//! applies.
//!
//! **What may stay uncut.** A slot or a neck is cut by a trochoid whose circles are as wide as
//! the part lets the tool centre move, down to circles of `walk::MIN_LOOP_RADIUS`. The walk
//! stops where neither an advance nor a loop measures within the limit: where the zone leaves
//! no room for such a circle. The chain ends there, and the pass is taken up again at its next
//! place free of material, if it has one. A pass too short for two plunges a quarter of the
//! tool radius apart is not entered. A part less than twice the corner radius wider than the
//! tool gets no pass at all; where that is a whole region it is named in a warning, else it
//! counts as a corner. The walls' corners keep the corner radius (`rings`). All of these leave
//! material a tool of this diameter reaches, and none is dropped silently
//! (`engagement_limited`): what the corner radius leaves is known from the passes alone and
//! comes as an info per corner; what a stopped walk leaves is found at the end of each level
//! (the material left within the reach of the pass along the walls, less `REACH_INSET`) and
//! comes as a warning per piece. Pieces up to `rest::MIN_AREA` are not reported, as everywhere.
//! What no tool of this diameter reaches is reported as `pocket` reports it (`unreachable`).
//!
//! **Feed modulation.** With `feed_modulation`, every move carries the feed scale of
//! `feed::move_scales` from the engagement it was planned with, at equal maximum chip load with
//! a straight cut at the stepover: moves in cleared space (most of a loop) run at up to
//! `feed::MAX_SCALE` times the cut feed. A move whose chip load changes along it is written in
//! parts, each with its own scale (`split`), so the cutting half of a circle, or the start of a
//! pass, does not set the feed of the rest. `feed::modulate` is not run on the chains: the walk
//! already measures every move on the material before it and takes the move's exact band (a
//! loop's exact disc) out of it with `geom::difference`, which is the work `feed::modulate`
//! would repeat.
//!
//! **Apart from a drawing.** [`Planner`] holds the checked parameters and plans one level of
//! any region on any material (`clear_level` takes the passes, the zone and the material apart
//! from a job): `plan` gives it a drawing's regions, `zlevel` each level of a 3D part.
//!
//! **The operation kind.** `pathcraft_job::Adaptive` is the job's `adaptive` kind;
//! `crate::adaptive_params` turns it into [`Adaptive`], and the kind reads the in-process
//! material (`reads_material`), since the plan depends on what the earlier operations left.
//!
//! **Determinism.** A region's level is planned by plain loops in a fixed order; the levels
//! with different material are planned side by side with the order-preserving `par` map, and
//! everything that accumulates across them is evaluated afterwards in order.

mod bow;
mod morph;
mod path;
mod rings;
mod split;
#[cfg(test)]
mod tests;
mod walk;

use crate::Bend;
use crate::Chain;
use crate::Context;
use crate::Diagnostic;
use crate::Plan;
use crate::Severity;
use crate::StrategyError;
use crate::Toolpath;
use crate::code;
use crate::engagement::EngagementError;
use crate::engagement::Sampling;
use crate::facing::DEFAULT_STEP_DOWN;
use crate::feed;
use crate::fixed_axis;
use crate::flat_end_mill;
use crate::par;
use crate::planar;
use crate::pocket;
use crate::rest;
use crate::track::Bend2;
use crate::track::Track;
use path::Out;
use path::Route;
use path::Zone;
use path::clear_at;
use pathcraft_geom::Cancel;
use pathcraft_geom::GeomError;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Region;
use pathcraft_geom::Segment;
use pathcraft_geom::Side;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::CutDirection;
use rings::Passes;
use walk::MIN_LOOP_RADIUS;
use walk::NO_CUT;
use walk::Walked;
use walk::Walker;

/// Caps on input-sized work (AGENTS.md rule 3).
pub const MAX_LEVELS: usize = 10_000;
/// Most passes of one region.
pub const MAX_RINGS: usize = 100_000;
/// Most loops on one level of a region.
pub const MAX_LOOPS: usize = 200_000;
/// Most points of the operation, and of one level of a region.
pub const MAX_POINTS: usize = 5_000_000;
/// Most entries (chains) on one level of a region.
pub const MAX_ENTRIES: usize = 10_000;
/// Most engagement samples of one measured move or loop.
pub const MAX_SAMPLES: usize = 1_000_000;

/// The spacing of the engagement samples along a move, as a share of the tool radius.
pub const SAMPLE_SPACING: f64 = 1.0 / 32.0;
/// How far (degrees) below the target the plan keeps every sample: what a finer sampling may
/// find between two samples.
pub const PLAN_MARGIN_DEG: f64 = 1.5;
/// A straight pass at the stepover must engage at least this much (degrees) less than the
/// target, so that the passes themselves fit under the plan's limit.
pub const STEPOVER_HEADROOM_DEG: f64 = 2.0;
/// The smallest and largest engagement target (degrees).
pub const MIN_TARGET_DEG: f64 = 10.0;
pub const MAX_TARGET_DEG: f64 = 180.0;
/// Most times a pass is taken up again after the walk stopped on it.
const MAX_RESUMES: usize = 16;
/// The radius of the lead arc onto a pass, in tool radii.
const LEAD_RADII: f64 = 3.0;
/// The longest straight link (in tool radii) from the tool, or from a free place, to a pass
/// through material.
const LINK_RADII: f64 = 4.0;
/// The share of the gap between two plunges whose cusps would engage the limit.
const PAIR_SHARE: f64 = 0.8;
/// The smallest gap between the two plunges of an entry, in tool radii.
const MIN_PAIR_RADII: f64 = 0.25;
/// The reach in which leftover is looked for is the zone grown by the tool radius less this
/// (mm), so that its edge runs inside the cut's edge along the walls instead of on it; leftover
/// thinner than this along the reach's edge is not seen.
const REACH_INSET: f64 = 0.01;
/// Pieces of leftover up to this area (mm²) are rounding of the material's boundaries.
const MIN_LEFT: f64 = 1e-4;
/// How far (mm) above a level its material is taken (as `pocket` does).
const EPS: f64 = 1e-9;
/// The largest spacing (mm) at which a pass around the stock's outline, and a lead or link on
/// a level open beside the stock, is checked to lie in the zone ([`fine_step`]).
const OPEN_SAMPLE: f64 = 0.1;
/// A pass around the stock's outline that engages less than this (degrees) is left to the
/// region's own passes: what it would cut is a sliver along a wall (thinner than 1.5 % of the
/// tool radius on a straight pass), which the pass along the walls takes.
const OPEN_MIN_DEG: f64 = 10.0;
/// What the offsets' arithmetic may leave of a distance from the stock's outline (mm).
const EDGE_TOL: f64 = 1e-6;
/// The most a link round the part's walls may engage (degrees): it runs where the level has
/// cut or in air, and this is the rounding of a cleared footprint's edge (a sliver under
/// 0.5 um deep on a 6 mm tool).
pub(crate) const LINK_DEG: f64 = 1.0;
/// How far (tool radii) back along the route it has just cut a link may leave from, besides
/// where the tool stands: away from the scallops the passes' ends leave along a wall.
const BACK_RADII: [f64; 4] = [0.25, 0.5, 1.0, 2.0];
/// Most ways of a link measured whole, and most straight moves onto or off a rail measured,
/// before the plan opens a new chain instead.
const MAX_LINK_TRIES: usize = 32;
const MAX_LEG_TRIES: usize = 256;
/// Where a link may join a rail towards its end (tool radii along the rail from its nearest
/// point).
const JOIN_RADII: [f64; 7] = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0, -2.0];
/// Most rails a level keeps for its links.
const MAX_RAILS: usize = 1024;
/// How far (tool radii) a bridge's pass may lie from the tool and from where the next piece
/// is entered ([`Level::bridge`]), and the most bridges measured for one entry.
const BRIDGE_RADII: f64 = 2.0;
const MAX_BRIDGE_TRIES: usize = 8;
/// How near (mm) a place's distance to the zone's edge comes to its distance to the zone's
/// edge beside the stock where that edge is the nearest (the material chain writes its arcs as
/// chords within 1e-4 mm).
const AIR_TOL: f64 = 1e-3;

/// The parameters of adaptive clearing, from the job's `adaptive` kind
/// (`crate::adaptive_params`) or built by a caller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adaptive {
    /// The largest radial engagement of a level move, degrees
    /// ([`MIN_TARGET_DEG`] to [`MAX_TARGET_DEG`]).
    pub target_engagement_deg: f64,
    /// Distance between passes as a fraction of the effective tool diameter, above 0 and at
    /// most 0.5; a straight pass at it must engage [`STEPOVER_HEADROOM_DEG`] less than the
    /// target.
    pub stepover: f64,
    /// The radius (mm) the corners of the inner passes are rounded with (Pateloup et al.); it
    /// is used up to the tool radius, and never below `corner_radius`.
    pub smoothing_radius: f64,
    /// The radius (mm) the corners of the pass along the walls keep, from 0.2 mm to the tool
    /// radius. What it leaves in the walls' corners is reported.
    pub corner_radius: f64,
    /// The radius (mm) of a corner loop and of a trochoid's circle, from 0.2 mm to the tool
    /// radius; where the region has less room, the largest circle that fits.
    pub loop_radius: f64,
    pub direction: CutDirection,
    /// Each move gets a feed scale from its engagement (`feed`).
    pub feed_modulation: bool,
}

impl Adaptive {
    /// The defaults for a tool of diameter `d` (mm): a target of 90° at a stepover of 0.2
    /// (a straight pass engages 53°; the rounded corners of the inner passes then mostly pass
    /// without loops), corners smoothed with the tool radius, the walls' corners with a
    /// twentieth of the diameter (at least 0.2 mm), loops and trochoids with circles of the tool
    /// radius (the widest clear the most per length of path, `walk`).
    pub fn for_tool(d: f64) -> Adaptive {
        Adaptive {
            target_engagement_deg: 90.0,
            stepover: 0.2,
            smoothing_radius: 0.5 * d,
            corner_radius: (0.05 * d).max(2.0 * MIN_LOOP_RADIUS),
            loop_radius: 0.5 * d,
            direction: CutDirection::Climb,
            feed_modulation: true,
        }
    }
}

/// The distance (mm) between the two plunges of an entry for a tool of `radius` and a plan
/// limit of `limit` radians: 0.8 of the gap whose cusps engage the limit.
pub fn pair_gap(radius: f64, limit: f64) -> f64 {
    PAIR_SHARE * 2.0 * radius * m::sin(0.5 * limit.min(m::PI))
}

/// Material the plan leaves although a tool of its diameter reaches it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Left {
    /// The region (its index in the selection) and the level.
    pub region: usize,
    pub z: f64,
    /// A point in the piece and its area (mm²).
    pub at: Vec2,
    pub area: f64,
}

/// A link of a level's plan in place of a new chain: its height and its moves in the plane
/// (`Level::link`).
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub z: f64,
    pub moves: Vec<Segment>,
}

/// What a plan did, beside its chains.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// The largest engagement any level move was planned with, degrees.
    pub max_engagement_deg: f64,
    /// Loops (corner loops and the circles of trochoids) and vertical plunges over all levels.
    pub loops: usize,
    pub plunges: usize,
    /// The links on levels open beside the stock that went on in the same chain round the
    /// part's walls, through what the level had cut or in air beside the stock, in place of a
    /// retract.
    pub links: Vec<Link>,
    /// The bridges cut on such levels where no link reached the next piece, each followed by a
    /// link where one then reached it (`Level::bridge`).
    pub bridges: Vec<Link>,
    /// Every piece of material left where the walk could not go on within the target, at every
    /// level.
    pub left: Vec<Left>,
    /// What the corner radius of the pass along the walls leaves in the walls' corners, on
    /// every level: the region, a point in the piece and its area (mm²).
    pub corners: Vec<(usize, Vec2, f64)>,
}

/// Why a level could not be planned.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Fail {
    Cancelled,
    Geom(String),
    TooLarge(String),
    Engagement(EngagementError),
    /// An entry at this point needs a plunge the tool cannot make.
    NoPlunge(Vec2),
    /// The stepover gives the region more than [`MAX_RINGS`] passes.
    TooManyPasses,
}

impl From<EngagementError> for Fail {
    fn from(e: EngagementError) -> Self {
        Fail::Engagement(e)
    }
}

impl From<GeomError> for Fail {
    fn from(e: GeomError) -> Self {
        Fail::Geom(e.to_string())
    }
}

/// What the plan of a level needs of the operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    /// The tool radius (mm).
    pub radius: f64,
    /// The plan's engagement limit, radians.
    pub limit: f64,
    pub loop_radius: f64,
    /// 1: the passes' inner side is on the left of travel; −1: on the right.
    pub side: f64,
    /// Feed modulation's nominal engagement (radians), when asked for.
    pub nominal: Option<f64>,
    /// Whether the tool can plunge into material.
    pub can_plunge: bool,
}

/// Where a region is open beside the stock (Z-level roughing's levels, `crate::zlevel`): the
/// stock's outline in the plane, which the region's outer boundary runs around with air outside
/// it, so that the passes along it can be cut from the stock's edge inwards and entered from
/// beside the stock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Open {
    /// The stock's outline.
    pub min: Vec2,
    pub max: Vec2,
    /// How far (mm) outside the outline the outermost pass runs: the region's outer boundary
    /// is the outline grown by this and by the planner's `base`.
    pub reach: f64,
    /// How far (mm) the tool keeps off the outline where it goes down beside it.
    pub clearance: f64,
    /// How far (mm) beyond `reach` the zone ends beside the stock.
    pub slack: f64,
    /// What a new chain costs on this level, in mm at the cut feed ([`cost`]'s chain term: the
    /// retract and the way back down). A link round the part's walls (`Level::link`) is taken
    /// in place of a new chain where it costs less; 0 takes none.
    pub chain_cost: f64,
    /// Whether a piece no link reaches may be reached over a bridge (`Level::bridge`).
    pub bridges: bool,
    /// Whether the passes inside the outer curve are the morphed curves of `morph` (one
    /// family from the stock's outline to the walls) instead of the passes around the
    /// outline.
    pub morph: bool,
}

impl Open {
    /// The distance (mm) of `p` from the outline: positive outside it, negative inside.
    pub(crate) fn outside(&self, p: Vec2) -> f64 {
        let dx = (self.min.x - p.x).max(p.x - self.max.x);
        let dy = (self.min.y - p.y).max(p.y - self.max.y);
        if dx <= 0.0 && dy <= 0.0 {
            dx.max(dy)
        } else {
            Vec2::new(dx.max(0.0), dy.max(0.0)).length()
        }
    }
}

/// One chain of a level's plan, in the plane.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chain2 {
    pub track: Track,
    /// One feed scale per move, empty without feed modulation.
    pub scales: Vec<f64>,
    /// Whether the chain's first point is entered through material (a plunge).
    pub enters: bool,
}

/// The plan of one region on one level's material.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LevelPlan {
    pub chains: Vec<Chain2>,
    /// The reachable material left: a point in each piece and its area.
    pub left: Vec<(Vec2, f64)>,
    pub max_engagement: f64,
    pub loops: usize,
    pub plunges: usize,
    /// The moves of each link that went on in the same chain through what the level had cut or
    /// in air, in place of a new chain (`Level::link`).
    pub links: Vec<Vec<Segment>>,
    /// The moves of each bridge the plan cut whole (`Level::bridge`), and whether it cut any,
    /// whole or in part.
    pub bridges: Vec<Vec<Segment>>,
    pub bridged: bool,
    pub at_min: (usize, Option<Vec2>),
    pub at_max: (usize, Option<Vec2>),
    /// The material left after every move of the plan: the given material less each move's
    /// exact band.
    pub remaining: Vec<Region>,
}

/// The state of a level's plan while its passes are cut.
struct Level<'a> {
    w: Walker<'a>,
    s: &'a Settings,
    /// Every pass of the region, for finding a free place.
    all: &'a [Vec<Route>],
    chains: Vec<Chain2>,
    out: Out,
    /// Whether `out` is a chain being written.
    open: bool,
    plunges: usize,
    avoid: Option<Side>,
    /// Where the region is open beside the stock, and its outermost pass that keeps the tool
    /// off the stock (where an entry from beside the stock goes down).
    edge: Option<(&'a Open, &'a Route)>,
    /// Whether the passes open to the stock's edge are being cut, from the edge inwards.
    outward: bool,
    /// The distance between passes (mm).
    over: f64,
    /// The spacing (mm) at which a lead or link is checked to lie in the zone: finer on a
    /// level open beside the stock ([`fine_step`]), whose leads run along the part's walls.
    fine: f64,
    /// On a level open beside the stock: the routes the tool has cut along to their end, each
    /// with whether it is a closed curve, and the pass in air beside the stock. Their footprint
    /// is cleared (or in air), so a link may run along them ([`Level::link`]).
    rails: Vec<(Route, bool)>,
    /// On a level open beside the stock: the route last cut along to its end, where the tool
    /// stands.
    last: Option<Route>,
    links: Vec<Vec<Segment>>,
    /// Whether a bridge is being cut ([`Level::bridge`]): no other bridge starts within it.
    bridging: bool,
    /// The moves of each bridge cut whole.
    bridges: Vec<Vec<Segment>>,
    /// Whether any bridge was cut, whole or in part.
    bridged: bool,
}

impl Level<'_> {
    fn close(&mut self) {
        if self.open && self.out.track.pts.len() > 1 {
            let out = std::mem::take(&mut self.out);
            self.chains.push(Chain2 {
                track: out.track,
                scales: if self.s.nominal.is_some() {
                    out.scales
                } else {
                    Vec::new()
                },
                enters: false,
            });
        }
        self.out = Out::default();
        self.open = false;
    }

    /// Starts a chain at `p`, which the tool reaches in air.
    fn open_at(&mut self, p: Vec2) -> Result<(), Fail> {
        self.close();
        if self.chains.len() >= MAX_ENTRIES {
            return Err(Fail::TooLarge(format!(
                "more than {MAX_ENTRIES} entries on one level of a region"
            )));
        }
        self.out = Out {
            track: Track::at(p),
            scales: Vec::new(),
            avoid: self.avoid,
        };
        self.open = true;
        Ok(())
    }

    /// A vertical plunge at `p`, unless the tool's footprint there is free already.
    fn plunge(&mut self, p: Vec2) -> Result<(), Fail> {
        if clear_at(&self.w.material, p, self.s.radius) {
            return Ok(());
        }
        if !self.s.can_plunge {
            return Err(Fail::NoPlunge(p));
        }
        self.close();
        self.chains.push(Chain2 {
            track: Track::at(p),
            scales: Vec::new(),
            enters: true,
        });
        self.plunges += 1;
        self.w.remove_disc(p, self.s.radius)
    }

    /// Cuts the closed pass `ring`.
    fn cut(&mut self, ring: &Route) -> Result<(), Fail> {
        self.w.cancel.check().map_err(|_| Fail::Cancelled)?;
        let whole: Vec<Segment> = ring.segments().collect();
        let least = if self.outward {
            m::deg_to_rad(OPEN_MIN_DEG)
        } else {
            NO_CUT
        };
        if self.w.measure(&whole)?.max <= least {
            return Ok(());
        }
        let route = match self.open.then(|| self.out.last()).flatten() {
            Some(q) => self.warm(q, ring)?,
            None => None,
        };
        let route = match route {
            Some(r) => r,
            None => match self.cold(ring)? {
                Some(r) => r,
                None => return Ok(()),
            },
        };
        if self.follow(route)? {
            self.rail(ring.clone(), true);
        }
        Ok(())
    }

    /// Keeps `route`, which the tool has just cut along, as a rail for links (on a level open
    /// beside the stock).
    fn rail(&mut self, route: Route, closed: bool) {
        if self.edge.is_some() && !route.is_empty() && self.rails.len() < MAX_RAILS {
            self.rails.push((route, closed));
        }
    }

    /// Walks `route` from the chain being written, which ends at its start: where the walk
    /// stops, the chain ends and the rest of the route is taken up again at its next place free
    /// of material (or a link goes on to it, [`Level::enter`]). Whether the whole route was
    /// cut.
    fn follow(&mut self, route: Route) -> Result<bool, Fail> {
        let mut route = route;
        for _ in 0..MAX_RESUMES {
            let Walked::Stuck(s, _) = self.w.walk(&route, &mut self.out)? else {
                if self.edge.is_some() {
                    self.rail(route.clone(), false);
                    self.last = Some(route);
                }
                return Ok(true);
            };
            self.last = None;
            if self.edge.is_some() {
                self.rail(Route::new(route.sub(0.0, s)), false);
            }
            // The walk stopped: the chain ends there, and the rest of the route goes on from
            // its next place free of material, if it has one. What stays uncut between the two
            // is found at the end.
            let total = route.len();
            let r = self.s.radius;
            let n = (((total - s) / (0.5 * r)).ceil().clamp(1.0, 4096.0)) as usize;
            let free = (1..n)
                .map(|k| s + (total - s) * k as f64 / n as f64)
                .find(|&at| {
                    route
                        .at(at)
                        .is_some_and(|(p, _)| clear_at(&self.w.material, p, r))
                });
            let rest = free.map(|at| Route::new(route.sub(at, total)));
            let Some((rest, (p, _))) = rest.and_then(|r| r.at(0.0).map(|a| (r, a))) else {
                self.close();
                return Ok(false);
            };
            let link = self.enter(p)?;
            route = joined(link, &rest);
        }
        Ok(false)
    }

    /// Goes on to `t`, where the tool's footprint is free: along a link where one costs less
    /// than a new chain ([`Level::link`]), else in a new chain that starts at `t`. The link's
    /// moves, which come before the route from `t`.
    fn enter(&mut self, t: Vec2) -> Result<Vec<Segment>, Fail> {
        if let Some(segs) = self.link(t)? {
            self.links.push(segs.clone());
            return Ok(segs);
        }
        if self.bridge(t)? {
            // A bridge along the pass `t` lies on can end there.
            if self
                .out
                .last()
                .is_some_and(|q| (t - q).length() <= 10.0 * path::MIN_PIECE)
            {
                return Ok(Vec::new());
            }
            if let Some(segs) = self.link(t)? {
                self.links.push(segs.clone());
                return Ok(segs);
            }
        }
        self.open_at(t)?;
        Ok(Vec::new())
    }

    /// Where no link reaches `t` (a piece open towards a part's wall starts on the far side of
    /// the band along that wall, which the region's own passes cut; see the module note): cuts
    /// a bridge, a straight move from the tool onto one of the region's passes and that pass in
    /// its own direction to its point nearest to `t`, so that a link can go on from there along
    /// what it cut. The bridge is taken only where the region's pass lies within
    /// [`BRIDGE_RADII`] of both ends, it lies in the zone, the whole of it measures within the
    /// plan's limit on the material as it stands (so the walk needs no loop on it), and its
    /// length with the ways from the tool and to `t` is below a link's budget: it cuts what the
    /// region's pass would cut later at the cut feed, which then runs there in cleared space.
    /// The candidates are taken shortest first and at most [`MAX_BRIDGE_TRIES`] of them are
    /// measured; the first that passes is cut. Whether a whole bridge was cut (the chain then
    /// goes on where it ends).
    fn bridge(&mut self, t: Vec2) -> Result<bool, Fail> {
        let Some((open, _)) = self.edge else {
            return Ok(false);
        };
        if !open.bridges || self.bridging {
            return Ok(false);
        }
        let Some(q) = self.open.then(|| self.out.last()).flatten() else {
            return Ok(false);
        };
        let scale = if self.s.nominal.is_some() {
            feed::MAX_SCALE
        } else {
            1.0
        };
        let budget = open.chain_cost * scale;
        if !budget.is_finite() {
            return Ok(false);
        }
        let reach = BRIDGE_RADII * self.s.radius;
        // Every pass of the region near both ends, with the part from its point nearest to the
        // tool to its point nearest to `t` in its own direction, by the way's length.
        let mut ways: Vec<(f64, usize, f64, f64)> = Vec::new();
        for (i, pass) in self.all.iter().flatten().enumerate() {
            let (Some((da, sa)), Some((db, sb))) = (pass.nearest(q), pass.nearest(t)) else {
                continue;
            };
            if da > reach || db > reach {
                continue;
            }
            let along = (sb - sa).rem_euclid(pass.len());
            let len = da + along + db;
            if along > path::MIN_PIECE && len < budget {
                ways.push((len, i, sa, along));
            }
        }
        ways.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for &(_, i, sa, along) in ways.iter().take(MAX_BRIDGE_TRIES) {
            let Some(pass) = self.all.iter().flatten().nth(i) else {
                continue;
            };
            let part = Route::new(pass.rotated(sa).sub(0.0, along));
            let Some((start, _)) = part.at(0.0) else {
                continue;
            };
            // The move onto the pass cuts into the band as the pass does.
            let mut segs = Vec::new();
            if (start - q).length() > 10.0 * path::MIN_PIECE {
                segs.push(line(q, start));
            }
            segs.extend(part.segments());
            let segs: Vec<Segment> = Route::new(segs).segments().collect();
            if !self.w.zone.holds(&segs, self.fine) {
                continue;
            }
            match self.w.measure(&segs) {
                Ok(p) if p.max <= self.s.limit => {}
                Err(Fail::Cancelled) => return Err(Fail::Cancelled),
                _ => continue,
            }
            self.bridging = true;
            let done = self.follow(Route::new(segs.clone()));
            self.bridging = false;
            // A bridge the walk stopped on has still cut some of the band.
            self.bridged = true;
            if !done? {
                return Ok(false);
            }
            self.bridges.push(segs);
            return Ok(self.open);
        }
        Ok(false)
    }

    /// A link from the tool to `t` in the chain being written, on a level open beside the
    /// stock (see the module note): moves in the zone that run only where the tool's footprint
    /// is cleared or in air, each measured to engage at most [`LINK_DEG`], and that cost less
    /// than a new chain (`Open::chain_cost`, the moves at feed modulation's highest scale). The
    /// tool leaves from where it stands, or from a little back along the route it has just cut
    /// (away from the wall it stopped at); it goes straight to a rail (a route it cut along
    /// before on this level, or the pass in air beside the stock), along it either way and
    /// straight on to `t`, or straight to `t`. The shortest such link that measures so is
    /// taken; `None` when none does.
    fn link(&mut self, t: Vec2) -> Result<Option<Vec<Segment>>, Fail> {
        let Some((open, _)) = self.edge else {
            return Ok(None);
        };
        let Some(q) = self.open.then(|| self.out.last()).flatten() else {
            return Ok(None);
        };
        let scale = if self.s.nominal.is_some() {
            feed::MAX_SCALE
        } else {
            1.0
        };
        let budget = open.chain_cost * scale;
        if !(budget.is_finite() && budget > (t - q).length()) {
            return Ok(None);
        }
        let r = self.s.radius;
        // Where the tool may leave from, with the moves back to there and their length.
        let mut exits: Vec<(Vec2, Vec<Segment>, f64)> = vec![(q, Vec::new(), 0.0)];
        let ends_here = |l: &&Route| {
            l.at(l.len())
                .is_some_and(|(p, _)| (p - q).length() <= EDGE_TOL)
        };
        if let Some(last) = self.last.as_ref().filter(ends_here) {
            let len = last.len();
            for k in BACK_RADII {
                let b = k * r;
                if b >= len {
                    break;
                }
                if let Some((p, _)) = last.at(len - b) {
                    exits.push((p, reversed(&last.sub(len - b, len)), b));
                }
            }
        }
        // Where a way may join each rail towards `t`: the rail's nearest point, or a little
        // along it either way, so that the move onto `t` comes in at a slant off the line the
        // passes' ends make along a wall.
        let joins: Vec<Vec<(f64, Vec2, f64)>> = self
            .rails
            .iter()
            .map(|(rail, closed)| {
                let Some((_, s0)) = rail.nearest(t) else {
                    return Vec::new();
                };
                let total = rail.len();
                JOIN_RADII
                    .iter()
                    .filter_map(|k| {
                        let s = s0 + k * r;
                        let s = if *closed {
                            s.rem_euclid(total)
                        } else if (0.0..=total).contains(&s) {
                            s
                        } else {
                            return None;
                        };
                        rail.at(s).map(|(b, _)| (s, b, (t - b).length()))
                    })
                    .collect()
            })
            .collect();
        // Every way, by its length: (length, exit, rail, the length along it the way joins at
        // and the join towards `t`).
        type Way = (f64, usize, Option<(usize, f64, usize)>);
        let mut ways: Vec<Way> = Vec::new();
        for (ei, (e, _, back)) in exits.iter().enumerate() {
            let direct = back + (t - *e).length();
            if direct < budget {
                ways.push((direct, ei, None));
            }
            for (ri, ((rail, closed), joins)) in self.rails.iter().zip(&joins).enumerate() {
                let Some((da, sa)) = rail.nearest(*e) else {
                    continue;
                };
                for (ji, &(sb, _, db)) in joins.iter().enumerate() {
                    let len = back + da + travel_len(rail, *closed, sa, sb) + db;
                    if len < budget {
                        ways.push((len, ei, Some((ri, sa, ji))));
                    }
                }
            }
        }
        ways.sort_by(|a, b| {
            let key = |w: &Way| w.2.map(|v| (v.0, v.2));
            a.0.total_cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(key(a).cmp(&key(b)))
        });
        // The straight moves off and onto a rail are measured once each (at most
        // `MAX_LEG_TRIES`), and a way is measured whole (at most `MAX_LINK_TRIES`) only where
        // both are clear.
        let most = m::deg_to_rad(LINK_DEG);
        // A way that cannot be measured (too many samples) is not taken.
        let clear = |w: &Walker, segs: &[Segment]| -> Result<bool, Fail> {
            if !w.zone.holds(segs, self.fine) {
                return Ok(false);
            }
            match w.measure(segs) {
                Ok(p) => Ok(p.max <= most),
                Err(Fail::Cancelled) => Err(Fail::Cancelled),
                Err(_) => Ok(false),
            }
        };
        let mut legs: Vec<((usize, usize, usize), bool)> = Vec::new();
        let (mut leg_tries, mut tries) = (0usize, 0usize);
        let mut leg = |w: &Walker, key: (usize, usize, usize), a: Vec2, b: Vec2| {
            if let Some(&(_, ok)) = legs.iter().find(|(k, _)| *k == key) {
                return Ok(Some(ok));
            }
            if (b - a).length() < path::MIN_PIECE {
                return Ok(Some(true));
            }
            if leg_tries >= MAX_LEG_TRIES {
                return Ok(None);
            }
            leg_tries += 1;
            let ok = clear(w, &[line(a, b)])?;
            legs.push((key, ok));
            Ok::<_, Fail>(Some(ok))
        };
        for &(_, ei, via) in &ways {
            if tries >= MAX_LINK_TRIES {
                break;
            }
            let Some((e, back, _)) = exits.get(ei) else {
                continue;
            };
            let mut segs = back.clone();
            let mut at = *e;
            if let Some((ri, sa, ji)) = via {
                let (Some((rail, closed)), Some(&(sb, b, _))) =
                    (self.rails.get(ri), joins.get(ri).and_then(|j| j.get(ji)))
                else {
                    continue;
                };
                let Some((a, _)) = rail.at(sa) else {
                    continue;
                };
                // Off the rail: keyed by exit and rail; onto `t`: by rail and join.
                if leg(&self.w, (0, ei, ri), at, a)? != Some(true)
                    || leg(&self.w, (1, ri, ji), b, t)? != Some(true)
                {
                    continue;
                }
                segs.push(line(at, a));
                segs.extend(travel(rail, *closed, sa, sb));
                at = b;
            }
            segs.push(line(at, t));
            let segs: Vec<Segment> = Route::new(segs).segments().collect();
            tries += 1;
            if clear(&self.w, &segs)? {
                return Ok(Some(segs));
            }
        }
        Ok(None)
    }

    /// An entry from beside the stock for `ring`, a pass open to the stock's edge being cut
    /// from the edge inwards (see the module note): the chain starts on the region's outermost
    /// pass that keeps the tool off the stock, beside the middle of `ring`'s longest straight
    /// move, and leads onto `ring` as from the pass before ([`Level::warm`]). `None` where there
    /// is no such pass, the tool there would not be in air, or no lead measures within the limit.
    fn beside_stock(&mut self, ring: &Route) -> Result<Option<Route>, Fail> {
        let Some((open, air)) = self.edge.filter(|_| self.outward) else {
            return Ok(None);
        };
        let r = self.s.radius;
        let aim = match ring.longest_line() {
            Some((start, len)) => ring.at(start + 0.5 * len),
            None => ring.at(0.0),
        };
        let Some((q, _)) = aim
            .and_then(|(p, _)| air.nearest(p))
            .and_then(|(_, s)| air.at(s))
        else {
            return Ok(None);
        };
        // The tool goes down there beside the stock: its footprint keeps the clearance off the
        // stock's outline, so no material stands over it at any height.
        if open.outside(q) < r + open.clearance - EDGE_TOL
            || !clear_at(&self.w.material, q, r)
            || self.w.zone.room(q) < -EDGE_TOL
        {
            return Ok(None);
        }
        self.open_at(q)?;
        match self.warm(q, ring)? {
            Some(route) => Ok(Some(route)),
            None => {
                self.out = Out::default();
                self.open = false;
                Ok(None)
            }
        }
    }

    /// Cuts `piece`, a part of a pass around the stock's outline that ends where the zone does
    /// (at a wall of the part): from the tool when it is near its start, else from its start
    /// where that is free, else along a lead arc from the cleared side ([`Level::lead_in`]).
    /// A piece none of these reach is left to the region's own passes, which come after.
    fn cut_open(&mut self, piece: &Route) -> Result<(), Fail> {
        self.w.cancel.check().map_err(|_| Fail::Cancelled)?;
        let whole: Vec<Segment> = piece.segments().collect();
        if self.w.measure(&whole)?.max < m::deg_to_rad(OPEN_MIN_DEG) {
            return Ok(());
        }
        let Some((start, _)) = piece.at(0.0) else {
            return Ok(());
        };
        let r = self.s.radius;
        if let Some(q) = self.open.then(|| self.out.last()).flatten() {
            let link = Segment {
                a: q,
                b: start,
                bulge: 0.0,
            };
            let near = (start - q).length();
            if near <= 10.0 * path::MIN_PIECE {
                return self.follow(piece.clone()).map(|_| ());
            }
            if near <= LINK_RADII * r
                && self.w.zone.holds(std::slice::from_ref(&link), self.fine)
                && self.w.measure(std::slice::from_ref(&link))?.max <= self.s.limit
            {
                let mut segs = vec![link];
                segs.extend(piece.segments());
                return self.follow(Route::new(segs)).map(|_| ());
            }
        }
        let entry = if clear_at(&self.w.material, start, r) {
            Some((start, piece.clone()))
        } else {
            self.lead_in(piece)
        };
        let Some((t, route)) = entry else {
            return Ok(());
        };
        let link = self.enter(t)?;
        self.follow(joined(link, &route)).map(|_| ())
    }

    /// An entry onto the open `piece` from its cleared side, starting where the tool's
    /// footprint is free (a pass or two out, where the passes before it cut): a lead arc
    /// tangent at its start; else a straight move to its start, square to it, along which the
    /// walk loops where it would pass the limit; else a lead arc a lead's length further on,
    /// where the arc would leave the zone before it (the piece's start is then left to the
    /// region's own passes). Where the entry starts, and the route from there: the entry and the
    /// piece from where it ends.
    fn lead_in(&self, piece: &Route) -> Option<(Vec2, Route)> {
        let r = self.s.radius;
        let lead_r = LEAD_RADII * r;
        let heights = [1.0, 1.5, 2.0, 3.0].map(|k| k * self.over);
        let (s0, d_s0) = piece.at(0.0)?;
        let arc_onto = |h: f64, ahead: f64| -> Option<(Vec2, Segment)> {
            if !(h > 0.0 && h < lead_r && ahead < piece.len()) {
                return None;
            }
            let theta = m::acos(1.0 - h / lead_r);
            let (p0, d0) = piece.at(ahead)?;
            let c = p0 + d0.perp() * (self.s.side * lead_r);
            let v = p0 - c;
            let (sn, cs) = (m::sin(-self.s.side * theta), m::cos(-self.s.side * theta));
            let start = c + Vec2::new(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
            Some((
                start,
                Segment {
                    a: start,
                    b: p0,
                    bulge: self.s.side * m::tan(theta / 4.0),
                },
            ))
        };
        let square = |h: f64| -> (Vec2, Segment) {
            let start = s0 + d_s0.perp() * (self.s.side * h);
            (
                start,
                Segment {
                    a: start,
                    b: s0,
                    bulge: 0.0,
                },
            )
        };
        let mut tries: Vec<(Vec2, Segment, f64)> = Vec::new();
        tries.extend(
            heights
                .iter()
                .filter_map(|&h| arc_onto(h, 0.0).map(|(p, a)| (p, a, 0.0))),
        );
        tries.extend(heights.iter().map(|&h| {
            let (p, a) = square(h);
            (p, a, 0.0)
        }));
        tries.extend(heights.iter().filter_map(|&h| {
            let ahead = lead_r * m::sin(m::acos(1.0 - (h / lead_r).min(1.0)));
            arc_onto(h, ahead).map(|(p, a)| (p, a, ahead))
        }));
        for (start, entry, ahead) in tries {
            if !clear_at(&self.w.material, start, r)
                || !self.w.zone.holds(std::slice::from_ref(&entry), self.fine)
            {
                continue;
            }
            let mut segs = vec![entry];
            segs.extend(piece.sub(ahead, piece.len()));
            return Some((start, Route::new(segs)));
        }
        None
    }

    /// The route from the tool at `q` onto `ring` and round it, in the chain being written:
    /// `None` when no link inside the zone is short or free enough.
    fn warm(&mut self, q: Vec2, ring: &Route) -> Result<Option<Route>, Fail> {
        let Some((h, s_near)) = ring.nearest(q) else {
            return Ok(None);
        };
        let total = ring.len();
        if h <= 10.0 * path::MIN_PIECE {
            return Ok(Some(ring.rotated(s_near)));
        }
        let r = self.s.radius;
        let lead_r = LEAD_RADII * r;
        // The lead arc ends tangent on the ring and starts as far inside it as the tool is.
        let theta = m::acos(1.0 - h.min(lead_r) / lead_r);
        // The lead ends tangent on the ring at the nearest point (the link then runs back along
        // the tool's own track, so the passes' starts stay where they are) or ahead of it; the
        // link to its start must run through cleared space.
        let advance = lead_r * m::sin(theta);
        for ahead in [0.0, advance] {
            let s0 = (s_near + ahead).rem_euclid(total);
            let Some((p0, d0)) = ring.at(s0) else {
                continue;
            };
            let c = p0 + d0.perp() * (self.s.side * lead_r);
            let v = p0 - c;
            let (sn, cs) = (m::sin(-self.s.side * theta), m::cos(-self.s.side * theta));
            let start = c + Vec2::new(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
            let mut segs = Vec::new();
            if (start - q).length() > 10.0 * path::MIN_PIECE {
                let link = Segment {
                    a: q,
                    b: start,
                    bulge: 0.0,
                };
                if self.w.measure(std::slice::from_ref(&link))?.max > self.s.limit {
                    continue;
                }
                segs.push(link);
            }
            segs.push(Segment {
                a: start,
                b: p0,
                bulge: self.s.side * m::tan(theta / 4.0),
            });
            if !self.w.zone.holds(&segs, self.fine) {
                continue;
            }
            segs.extend(ring.rotated(s0).segments());
            return Ok(Some(Route::new(segs)));
        }
        // Straight to the nearest point of the ring, when it is near: the walk loops into the
        // material on the way.
        if h <= LINK_RADII * r
            && let Some((pn, _)) = ring.at(s_near)
        {
            let mut segs = vec![Segment {
                a: q,
                b: pn,
                bulge: 0.0,
            }];
            if self.w.zone.holds(&segs, self.fine) {
                segs.extend(ring.rotated(s_near).segments());
                return Ok(Some(Route::new(segs)));
            }
        }
        Ok(None)
    }

    /// An entry for `ring` (see the module note): the route to walk from the chain it opens,
    /// or `None` when the ring is too short for two plunges (what then stays uncut is reported).
    fn cold(&mut self, ring: &Route) -> Result<Option<Route>, Fail> {
        let r = self.s.radius;
        let total = ring.len();
        // 1. A free place on the ring.
        let n = ((total / (0.5 * r)).ceil().clamp(1.0, 4096.0)) as usize;
        for k in 0..n {
            let s = total * k as f64 / n as f64;
            if let Some((p, _)) = ring.at(s)
                && clear_at(&self.w.material, p, r)
            {
                let link = self.enter(p)?;
                return Ok(Some(joined(link, &ring.rotated(s))));
            }
        }
        // 1b. From beside the stock, for a pass open to the stock's edge.
        if let Some(route) = self.beside_stock(ring)? {
            return Ok(Some(route));
        }
        // 2. A free place on another pass, joined by a straight move in the zone.
        let mut best: Option<(f64, Vec2, f64)> = None;
        for other in self.all.iter().flatten() {
            let len = other.len();
            let n = ((len / r).ceil().clamp(1.0, 1024.0)) as usize;
            for k in 0..n {
                let Some((p, _)) = other.at(len * k as f64 / n as f64) else {
                    continue;
                };
                let Some((dist, s)) = ring.nearest(p) else {
                    continue;
                };
                if best.is_some_and(|(b, ..)| dist >= b)
                    || (self.s.can_plunge && dist > LINK_RADII * r)
                    || !clear_at(&self.w.material, p, r)
                {
                    continue;
                }
                let Some((to, _)) = ring.at(s) else { continue };
                let link = [Segment {
                    a: p,
                    b: to,
                    bulge: 0.0,
                }];
                if self.w.zone.holds(&link, self.fine) {
                    best = Some((dist, p, s));
                }
            }
        }
        if let Some((_, p, s)) = best
            && let Some((to, _)) = ring.at(s)
        {
            let mut segs = self.enter(p)?;
            segs.push(line(p, to));
            segs.extend(ring.rotated(s).segments());
            return Ok(Some(Route::new(segs)));
        }
        // 3. Two plunges on the ring.
        // A pass shorter than four gaps is too tight to open from two holes on it (the holes
        // would all but coincide): it is left to the next pass out, whose loops reach over it.
        let gap = pair_gap(r, self.s.limit).min(total / 4.0);
        if gap < MIN_PAIR_RADII * r {
            return Ok(None);
        }
        let s0 = match ring.longest_line() {
            Some((start, len)) if len >= 1.5 * gap => start + 0.5 * (len - gap),
            _ => 0.0,
        };
        let (Some((second, _)), Some((first, _))) = (ring.at(s0), ring.at(s0 + gap)) else {
            return Ok(None);
        };
        self.plunge(first)?;
        self.plunge(second)?;
        self.open_at(second)?;
        Ok(Some(ring.rotated(s0)))
    }
}

/// Plans one level of `ground`'s region on `material`: the passes open to the stock's edge
/// from the edge inwards, then every depth's curves from the deepest outwards, the tool centre
/// kept in the zone. What stays uncut is what lies within the reach of the pass along the walls.
///
/// `zlevel` plans a level of a 3D part with it ([`Planner::clear`]): the level's material as
/// `material`, the passes from the level's own region.
fn clear_level(
    ground: &Ground,
    material: &[Region],
    s: &Settings,
    reverse: bool,
    cancel: &Cancel,
) -> Result<LevelPlan, Fail> {
    let (passes, zone, outside) = (&ground.passes, &ground.zone, &ground.outside);
    if material.is_empty() {
        return Ok(LevelPlan::default());
    }
    let sampling = Sampling {
        spacing: s.radius * SAMPLE_SPACING,
        max_samples: MAX_SAMPLES,
    };
    let avoid = Some(if reverse { Side::Left } else { Side::Right });
    let mut level = Level {
        w: Walker::new(
            material.to_vec(),
            zone,
            s.radius,
            s.limit,
            s.loop_radius,
            s.side,
            sampling,
            s.nominal,
            cancel,
        ),
        s,
        all: &passes.rings,
        chains: Vec::new(),
        out: Out::default(),
        open: false,
        plunges: 0,
        avoid,
        edge: ground.edge.as_ref().zip(ground.air.as_ref()),
        outward: false,
        over: ground.over,
        fine: if ground.edge.is_some() {
            fine_step(s.radius, ground.rho)
        } else {
            0.25 * s.radius
        },
        rails: Vec::new(),
        last: None,
        links: Vec::new(),
        bridging: false,
        bridges: Vec::new(),
        bridged: false,
    };
    // Where the region is open beside the stock, the passes around the stock's outline first,
    // from the edge inwards (`Ground::open`).
    if let Some((_, air)) = level.edge {
        level.rail(air.clone(), true);
        level.outward = true;
        for pieces in &ground.open {
            let mut todo: Vec<&(Route, bool)> = pieces.iter().collect();
            while !todo.is_empty() {
                // The piece nearest to the tool comes next (the first without a tool position).
                let at = level.open.then(|| level.out.last()).flatten();
                let pick = at.map_or(0, |q| {
                    todo.iter()
                        .enumerate()
                        .map(|(i, (r, closed))| {
                            let d = if *closed {
                                r.nearest(q).map(|n| n.0)
                            } else {
                                r.at(0.0).map(|(p, _)| (p - q).length())
                            };
                            (d.unwrap_or(f64::INFINITY), i)
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                        .map_or(0, |(_, i)| i)
                });
                let (piece, closed) = todo.remove(pick.min(todo.len().saturating_sub(1)));
                if *closed {
                    level.cut(piece)?;
                } else {
                    level.cut_open(piece)?;
                }
            }
        }
        level.outward = false;
    }
    // Each depth's curves from the deepest outwards; after a depth, the curves of the narrow
    // parts under it, the shallowest first: a trochoid along the pass around them has mostly
    // left them nothing to cut.
    let depths = passes.rings.len();
    // For each depth, the depths that hold curves cut after it.
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); depths];
    for (j, roots) in passes.under.iter().enumerate() {
        for root in roots.iter().flatten() {
            if let Some(list) = after.get_mut(*root)
                && list.last() != Some(&j)
            {
                list.push(j);
            }
        }
    }
    let groups = (0..depths).rev().flat_map(|k| {
        let narrow = after.get(k).map_or(&[][..], Vec::as_slice);
        std::iter::once((k, None)).chain(narrow.iter().map(move |&j| (j, Some(k))))
    });
    for (depth, under) in groups {
        let (Some(curves), Some(roots)) = (passes.rings.get(depth), passes.under.get(depth)) else {
            continue;
        };
        let mut todo: Vec<&Route> = curves
            .iter()
            .zip(roots)
            .filter(|(_, root)| **root == under)
            .map(|(r, _)| r)
            .collect();
        while !todo.is_empty() {
            // The curve nearest to the tool comes next (the first without a tool position).
            let at = level.open.then(|| level.out.last()).flatten();
            let pick = at.map_or(0, |q| {
                todo.iter()
                    .enumerate()
                    .map(|(i, r)| (r.nearest(q).map_or(f64::INFINITY, |n| n.0), i))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                    .map_or(0, |(_, i)| i)
            });
            let ring = todo.remove(pick.min(todo.len().saturating_sub(1)));
            level.cut(ring)?;
        }
    }
    level.close();
    // What the pass along the walls reaches and the plan left: the material less everything
    // outside that reach.
    let left: Vec<(Vec2, f64)> =
        pathcraft_geom::difference(&level.w.material, outside, OffsetLimits::default())
            .map_err(|e| Fail::Geom(format!("finding what is left uncut: {e}")))?
            .iter()
            .filter(|g| g.area() > MIN_LEFT)
            .filter_map(|g| Some((g.outer().vertices().first()?.p, g.area())))
            .collect();
    let t = level.w.tally;
    Ok(LevelPlan {
        chains: level.chains,
        left,
        max_engagement: t.max_engagement,
        loops: t.loops,
        plunges: level.plunges,
        links: level.links,
        bridges: level.bridges,
        bridged: level.bridged,
        at_min: t.at_min,
        at_max: t.at_max,
        remaining: level.w.material,
    })
}

/// What the plan of a level needs of its region, whatever the level's material: the passes, the
/// tool-centre zone and everything beyond the passes' reach.
#[derive(Debug, Clone)]
pub(crate) struct Ground {
    passes: Passes,
    zone: Zone,
    /// Everything beyond the reach of the pass along the walls.
    outside: Vec<Region>,
    /// What the corner radius of the pass along the walls leaves of the zone's reach: a point
    /// in each piece and its area (mm²).
    pub corners: Vec<(Vec2, f64)>,
    /// Where the region is open beside the stock; the pass in air beside it there; and the
    /// passes around the stock's outline inside that one, from the edge inwards
    /// ([`open_passes`]).
    edge: Option<Open>,
    air: Option<Route>,
    open: Vec<Pieces>,
    /// The distance between passes (mm) and the smallest radius of a pass's corners away from
    /// the walls.
    over: f64,
    rho: f64,
}

impl Ground {
    /// The same ground with bridges turned off (`Open::bridges`).
    pub(crate) fn without_bridges(&self) -> Ground {
        let mut g = self.clone();
        if let Some(e) = g.edge.as_mut() {
            e.bridges = false;
        }
        g
    }
}

/// The pieces of a pass in the zone, each with whether it is the whole closed pass.
type Pieces = Vec<(Route, bool)>;

/// The passes around `open`'s outline (see the module note): closed curves `over` apart from
/// the outline grown by `open.reach` inwards, their corners rounded with `rho`, each travelled
/// with the outline's inside on its right (`reverse`: on its left). The first, the reach
/// outside the outline, is the pass in air beside the stock, where the tool goes down; it is
/// `None` (and there are no others) unless all of it lies in `zone`. Each of the others comes
/// as its pieces in the zone, each with whether it is the whole curve; a piece ends where the
/// zone does, at a wall of the part.
fn open_passes(
    open: &Open,
    over: f64,
    rho: f64,
    zone: &Zone,
    r: f64,
    reverse: bool,
    cancel: &Cancel,
) -> Result<(Option<Route>, Vec<Pieces>), Fail> {
    let step = fine_step(r, rho);
    let mut air = None;
    let mut rings = Vec::new();
    let mut pieces_left = MAX_ENTRIES;
    for k in 0..=MAX_RINGS {
        cancel.check().map_err(|_| Fail::Cancelled)?;
        // The curve runs `d` outside the outline: the outline moved out by `d - g`, rounded
        // with `g`.
        let d = open.reach - over * k as f64;
        let g = d.max(rho);
        let (min, max) = (
            open.min - Vec2::new(d - g, d - g),
            open.max + Vec2::new(d - g, d - g),
        );
        let (w, h) = (max.x - min.x, max.y - min.y);
        if !(g > 0.0 && w > 2.0 * path::MIN_PIECE && h > 2.0 * path::MIN_PIECE) {
            // The last: the outline's middle line, which the curves round it leave a band
            // along (less than a pass wide).
            let (lo, hi) = (open.min, open.max);
            let half = 0.5 * (hi.x - lo.x).min(hi.y - lo.y);
            let mid = (lo + hi) * 0.5;
            let (a, b) = if hi.x - lo.x >= hi.y - lo.y {
                (Vec2::new(lo.x + half, mid.y), Vec2::new(hi.x - half, mid.y))
            } else {
                (Vec2::new(mid.x, lo.y + half), Vec2::new(mid.x, hi.y - half))
            };
            let line = Route::new([Segment { a, b, bulge: 0.0 }]);
            if k > 0 && !line.is_empty() {
                let pieces = clip(&line, false, open, zone, step, r);
                if !pieces.is_empty() {
                    rings.push(pieces);
                }
            }
            break;
        }
        let Ok(region) = crate::zlevel::material::grown_rect(min, max, g) else {
            break;
        };
        // Against the boundary's own direction (counter-clockwise): the inside on the right.
        let ring = Route::of(region.outer(), !reverse);
        if ring.is_empty() {
            break;
        }
        let pieces = clip(&ring, true, open, zone, step, r);
        if k == 0 {
            match pieces.as_slice() {
                [(whole, true)] => air = Some(whole.clone()),
                _ => break,
            }
            continue;
        }
        pieces_left = pieces_left.saturating_sub(pieces.len());
        if pieces_left == 0 {
            return Err(Fail::TooLarge(format!(
                "more than {MAX_ENTRIES} pieces of passes around the stock on one level"
            )));
        }
        rings.push(pieces);
    }
    Ok((air, rings))
}

/// The `k`-th curve around `open`'s outline of [`open_passes`] as the region it bounds: the
/// outline grown by `open.reach` less `k` times `over`, its corners rounded with `rho`. `None`
/// where that leaves no room.
fn outline_curve(open: &Open, over: f64, rho: f64, k: usize) -> Option<Region> {
    let d = open.reach - over * k as f64;
    let g = d.max(rho);
    let (min, max) = (
        open.min - Vec2::new(d - g, d - g),
        open.max + Vec2::new(d - g, d - g),
    );
    let (w, h) = (max.x - min.x, max.y - min.y);
    if !(g > 0.0 && w > 2.0 * path::MIN_PIECE && h > 2.0 * path::MIN_PIECE) {
        return None;
    }
    crate::zlevel::material::grown_rect(min, max, g).ok()
}

/// The spacing (mm) at which a curve whose radius is at least `rho` (or a line) is checked to
/// lie in the zone, for a tool of radius `r`. Between two samples s apart it can reach at most
/// s²/8 · (1/ρ + 1/R) into a rounded corner of the zone's edge (whose radius is at least R:
/// the part grown by the tool's reach); at s² = 4·`WALL_MARGIN` / (1/ρ + 1/R) that is half the
/// wall margin the zone keeps off the part.
fn fine_step(r: f64, rho: f64) -> f64 {
    let k = 1.0 / r + 1.0 / rho.min(r);
    let s = (4.0 * crate::WALL_MARGIN / k).sqrt();
    if s.is_finite() && s > 0.0 {
        s.min(OPEN_SAMPLE)
    } else {
        OPEN_SAMPLE
    }
}

/// The pieces of `ring` (a closed curve when `closed`) in `zone` and a tool radius `r` off the
/// zone's edge along the part's walls (`open` says where the edge beside the stock is), sampled
/// `step` apart, with whether a piece is the whole closed curve: each ends where the ring leaves
/// that, found to within 1e-6 mm on its inside. Pieces shorter than a quarter of `r` are left out (the
/// region's own passes cut there).
fn clip(
    ring: &Route,
    closed: bool,
    open: &Open,
    zone: &Zone,
    step: f64,
    r: f64,
) -> Vec<(Route, bool)> {
    let total = ring.len();
    let n = ((total / step).ceil().clamp(4.0, 4_000_000.0)) as usize;
    let at = |j: usize| total * j as f64 / n as f64;
    // In the zone, and a tool radius off its edge unless that edge is the one beside the stock:
    // the walls' own passes cut the band along them, towards the walls.
    let inside = |s: f64| {
        ring.at(s).is_some_and(|(p, _)| {
            let room = zone.room(p);
            let air = open.reach + open.slack - open.outside(p);
            room >= -EDGE_TOL && (room >= r || room >= air - AIR_TOL)
        })
    };
    // Samples 0..n; a closed ring's sample n is its sample 0.
    let count = if closed { n } else { n + 1 };
    let flags: Vec<bool> = (0..count).map(|j| inside(at(j))).collect();
    let Some(first_out) = flags.iter().position(|f| !f) else {
        return vec![(ring.clone(), closed)];
    };
    // Where the ring crosses the zone's edge between an inside and an outside sample.
    let edge = |s_in: f64, s_out: f64| {
        let (mut a, mut b) = (s_in, s_out);
        for _ in 0..40 {
            if (b - a).abs() <= EDGE_TOL {
                break;
            }
            let mid = 0.5 * (a + b);
            let wrapped = if closed { mid.rem_euclid(total) } else { mid };
            if inside(wrapped) {
                a = mid;
            } else {
                b = mid;
            }
        }
        a
    };
    // The runs of inside samples, as sample numbers: a closed ring's from its first outside
    // sample round once (none across its end), an open route's from its start.
    let begin = if closed { first_out } else { 0 };
    let flag = |j: usize| flags.get(j % count).copied().unwrap_or(false);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut j = begin;
    while j < begin + count {
        if !flag(j) {
            j += 1;
            continue;
        }
        let start = j;
        while j < begin + count && flag(j) {
            j += 1;
        }
        runs.push((start, j - 1));
    }
    let dt = total / n as f64;
    let mut out = Vec::new();
    for (a, b) in runs {
        let s0 = if !closed && a == 0 {
            0.0
        } else {
            edge(at(a), at(a) - dt)
        };
        let s1 = if !closed && b == n {
            total
        } else {
            edge(at(b), at(b) + dt)
        };
        if s1 - s0 < 0.25 * r {
            continue;
        }
        let piece = if closed {
            Route::new(ring.rotated(s0.rem_euclid(total)).sub(0.0, s1 - s0))
        } else {
            Route::new(ring.sub(s0, s1))
        };
        if !piece.is_empty() {
            out.push((piece, false));
        }
    }
    out
}

/// What a level's plan costs, in mm at the cut feed: each move's length over its feed scale,
/// the scale no higher than `cap` (the machine runs no cutting move faster, [`scale_cap`]),
/// and `chain_cost` for each chain (the retract before it and the way down to it, which
/// linking adds).
pub(crate) fn cost(plan: &LevelPlan, chain_cost: f64, cap: f64) -> f64 {
    let moves: f64 = plan
        .chains
        .iter()
        .map(|c| {
            let t = &c.track;
            t.pts
                .windows(2)
                .enumerate()
                .map(|(k, w)| {
                    let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
                        return 0.0;
                    };
                    let len = match t.bends.get(k).copied().unwrap_or(Bend2::Straight) {
                        Bend2::Straight => (b - a).length(),
                        Bend2::Arc { center, ccw } => {
                            let (r0, r1) = (a - center, b - center);
                            let (a0, a1) = (m::atan2(r0.y, r0.x), m::atan2(r1.y, r1.x));
                            let turn = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(2.0 * m::PI);
                            r0.length() * turn
                        }
                    };
                    let scale = c.scales.get(k).copied().filter(|s| *s > 0.0).unwrap_or(1.0);
                    len / scale.min(cap)
                })
                .sum::<f64>()
        })
        .sum();
    moves + chain_cost * plan.chains.len() as f64
}

/// The highest feed scale [`cost`] counts for `ctx`'s operation: the machine's cutting limit
/// over the cut feed (`Context::feed_cap`), at most [`feed::MAX_SCALE`]; that bound where the
/// machine is not known.
pub(crate) fn scale_cap(ctx: &Context) -> f64 {
    ctx.feed_cap
        .filter(|c| c.is_finite() && *c > 0.0)
        .map_or(feed::MAX_SCALE, |c| c.min(feed::MAX_SCALE))
}

/// The straight move from `a` to `b`.
fn line(a: Vec2, b: Vec2) -> Segment {
    Segment { a, b, bulge: 0.0 }
}

/// `segs` travelled the other way.
fn reversed(segs: &[Segment]) -> Vec<Segment> {
    segs.iter()
        .rev()
        .map(|g| Segment {
            a: g.b,
            b: g.a,
            bulge: -g.bulge,
        })
        .collect()
}

/// `link` before `route`.
fn joined(link: Vec<Segment>, route: &Route) -> Route {
    Route::new(link.into_iter().chain(route.segments()))
}

/// How far it is along `rail` (a closed curve when `closed`, then either way round) from
/// length `sa` to length `sb`.
fn travel_len(rail: &Route, closed: bool, sa: f64, sb: f64) -> f64 {
    let d = (sb - sa).abs();
    if closed { d.min(rail.len() - d) } else { d }
}

/// The moves along `rail` from length `sa` to length `sb`, the shorter way round a closed
/// curve ([`travel_len`]).
fn travel(rail: &Route, closed: bool, sa: f64, sb: f64) -> Vec<Segment> {
    let total = rail.len();
    let (lo, hi) = (sa.min(sb), sa.max(sb));
    let inner = rail.sub(lo, hi);
    let round = closed && hi - lo > total - (hi - lo);
    // From `lo` to `hi` inside, or from `hi` round the end to `lo`.
    let forward = if round {
        let mut segs = rail.sub(hi, total);
        segs.extend(rail.sub(0.0, lo));
        segs
    } else {
        inner
    };
    match (round, sa <= sb) {
        (false, true) | (true, false) => forward,
        _ => reversed(&forward),
    }
}

/// Adaptive clearing's checked parameters for one tool: what plans a level's material apart
/// from any job (`plan` for a drawing's regions, `zlevel` for the levels of a 3D part).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Planner {
    settings: Settings,
    layout: rings::Layout,
    /// The engagement target (degrees) and the stepover (a fraction of the diameter).
    pub target: f64,
    pub stepover: f64,
}

impl Planner {
    /// Checks `a` for a flat tool of diameter `d` (mm) whose centre stays `base` (mm) inside a
    /// region. Every number is checked before it is used (golden rule 3); an error names its
    /// field under `at` (the pointer of the parameters, `…/kind/adaptive`).
    pub(crate) fn new(
        a: &Adaptive,
        d: f64,
        base: f64,
        can_plunge: bool,
        at: &str,
    ) -> Result<Planner, StrategyError> {
        let r = d / 2.0;
        let bad = |field: &str, msg: String| {
            Err(StrategyError::new(
                code::INVALID_VALUE,
                format!("{at}/{field}"),
                msg,
            ))
        };
        let target = a.target_engagement_deg;
        if !(target.is_finite() && (MIN_TARGET_DEG..=MAX_TARGET_DEG).contains(&target)) {
            return bad(
                "target_engagement_deg",
                format!("{target} must be from {MIN_TARGET_DEG} to {MAX_TARGET_DEG} degrees"),
            );
        }
        if !(a.stepover.is_finite() && a.stepover > 0.0 && a.stepover <= 0.5) {
            return bad(
                "stepover",
                format!("{} must be above 0 and at most 0.5", a.stepover),
            );
        }
        let nominal = feed::nominal_engagement(a.stepover)
            .map_err(|e| StrategyError::new(e.code(), format!("{at}/stepover"), e.to_string()))?;
        let limit = m::deg_to_rad(target - PLAN_MARGIN_DEG);
        if nominal > m::deg_to_rad(target - STEPOVER_HEADROOM_DEG) {
            let most = 0.5 * (1.0 - m::cos(m::deg_to_rad(target - STEPOVER_HEADROOM_DEG)));
            return bad(
                "stepover",
                format!(
                    "a straight pass at a stepover of {} engages {:.1}°, which leaves less than \
                     {STEPOVER_HEADROOM_DEG}° below the target of {target}°; use a stepover of at \
                     most {:.3} or a larger target",
                    a.stepover,
                    nominal.to_degrees(),
                    (most * 1000.0).floor() / 1000.0
                ),
            );
        }
        let least = 2.0 * MIN_LOOP_RADIUS;
        for (field, value) in [
            ("corner_radius", a.corner_radius),
            ("loop_radius", a.loop_radius),
        ] {
            if !(value.is_finite() && value >= least && value <= r) {
                return bad(
                    field,
                    format!("{value} must be from {least} mm to the tool radius {r} mm"),
                );
            }
        }
        if !(a.smoothing_radius.is_finite() && a.smoothing_radius >= 0.0) {
            return bad(
                "smoothing_radius",
                format!("{} must be 0 or more", a.smoothing_radius),
            );
        }
        let reverse = a.direction == CutDirection::Conventional;
        Ok(Planner {
            settings: Settings {
                radius: r,
                limit,
                loop_radius: a.loop_radius,
                side: if reverse { -1.0 } else { 1.0 },
                nominal: a.feed_modulation.then_some(nominal),
                can_plunge,
            },
            layout: rings::Layout {
                base,
                over: a.stepover * d,
                wall_radius: a.corner_radius,
                inner_radius: a.smoothing_radius.min(r).max(a.corner_radius),
                reverse,
            },
            target,
            stepover: a.stepover,
        })
    }

    /// The passes of `region`, whose tool-centre zone is `zone` (the region shrunk by the
    /// planner's `base`), and what bounds them. `None` when the region leaves no room for a
    /// pass with the corner radius. With `open`, the passes that run around the stock's
    /// outline are cut from the stock's edge inwards and entered from beside it.
    pub(crate) fn ground(
        &self,
        region: &Region,
        zone: &[Region],
        open: Option<&Open>,
        cancel: &Cancel,
    ) -> Result<Option<Ground>, Fail> {
        let r = self.settings.radius;
        // No region holds more passes than half its smaller side has room for; so many are
        // refused before the first is built.
        let bb = region.bbox();
        let most = 0.5 * (bb.max.x - bb.min.x).min(bb.max.y - bb.min.y) / self.layout.over;
        if !(most.is_finite() && most <= MAX_RINGS as f64) {
            return Err(Fail::TooManyPasses);
        }
        let passes = rings::passes(region, &self.layout, cancel)?;
        if passes.rings.is_empty() {
            return Ok(None);
        }
        let grow = |set: &[Region], by: f64| -> Result<Vec<Region>, Fail> {
            let mut out = Vec::new();
            for g in set {
                out.extend(g.offset(by, OffsetLimits::default())?);
            }
            Ok(out)
        };
        // Everything outside the reach of the pass along the walls: a frame around the region
        // with the reach cut out of it.
        let pad = Vec2::new(2.0 * r, 2.0 * r);
        let mut outside = vec![path::frame(bb.min - pad, bb.max + pad)?];
        for g in grow(&passes.walls, r - REACH_INSET)? {
            outside = pathcraft_geom::difference(
                &outside,
                std::slice::from_ref(&g),
                OffsetLimits::default(),
            )?;
        }
        // What the pass along the walls reaches, and what its corner radius leaves of the
        // zone's reach.
        let corners = rest::pieces(&grow(zone, r)?, &grow(&passes.walls, r)?, r, cancel)
            .map_err(|_| Fail::Cancelled)?;
        let (air, open_rings) = match open {
            Some(o) => open_passes(
                o,
                self.layout.over,
                self.layout.inner_radius,
                &Zone::new(zone),
                r,
                self.layout.reverse,
                cancel,
            )?,
            None => (None, Vec::new()),
        };
        // The morphed passes in place of the passes around the outline: from the first of those
        // where it lies whole in the zone, else from the pass in air beside the stock.
        let open_rings = match open {
            Some(o) if o.morph => {
                let rho = self.layout.inner_radius;
                let k = match open_rings.first().map(Vec::as_slice) {
                    Some([(_, true)]) => 1,
                    _ => 0,
                };
                if air.is_none() {
                    return Ok(None);
                }
                let Some(outer) = outline_curve(o, self.layout.over, rho, k) else {
                    return Ok(None);
                };
                match morph::passes(
                    &outer,
                    zone,
                    &Zone::new(zone),
                    self.layout.over,
                    rho,
                    fine_step(r, rho),
                    self.layout.reverse,
                    cancel,
                )? {
                    Some(p) => p,
                    None => return Ok(None),
                }
            }
            _ => open_rings,
        };
        Ok(Some(Ground {
            passes,
            zone: Zone::new(zone),
            outside,
            corners,
            edge: open.copied(),
            open: open_rings,
            air,
            over: self.layout.over,
            rho: self.layout.inner_radius,
        }))
    }

    /// Plans one level of `ground`'s region on `material` ([`clear_level`]).
    pub(crate) fn clear(
        &self,
        ground: &Ground,
        material: &[Region],
        cancel: &Cancel,
    ) -> Result<LevelPlan, Fail> {
        clear_level(
            ground,
            material,
            &self.settings,
            self.layout.reverse,
            cancel,
        )
    }

    /// The error for a level that could not be planned: `place` names the region or level
    /// ("region 2"), `at` is the pointer of the parameters and `tool` the tool's number.
    pub(crate) fn error(
        &self,
        f: Fail,
        op: &str,
        at: &str,
        place: &str,
        tool: u32,
    ) -> StrategyError {
        match f {
            Fail::Cancelled => crate::cancelled(op),
            Fail::Geom(e) => StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/geometry"),
                format!("{place}: {e}"),
            ),
            Fail::TooLarge(e) => StrategyError::new(code::TOO_LARGE, format!("{op}/geometry"), e),
            Fail::Engagement(e) => StrategyError::new(e.code(), at, e.to_string()),
            Fail::NoPlunge(p) => StrategyError::new(
                code::INVALID_VALUE,
                format!("{op}/tool"),
                format!(
                    "{place} is closed material near {p}: adaptive clearing enters it with two \
                     vertical plunges (a ramp or a helix would leave a floor the next level move \
                     cuts at full width), and tool T{tool} cannot plunge; use a tool that cuts at \
                     its centre, or open a hole of at least the tool's diameter there first"
                ),
            ),
            Fail::TooManyPasses => StrategyError::new(
                code::TOO_LARGE,
                format!("{at}/stepover"),
                format!(
                    "a stepover of {} gives {place} more than {MAX_RINGS} passes",
                    self.stepover
                ),
            ),
        }
    }
}

/// One region's geometry, shared by its levels.
struct RegionPlan {
    ri: usize,
    ground: Ground,
    /// The distinct materials of the levels, and each level's index into them.
    materials: Vec<Vec<Region>>,
    of_level: Vec<usize>,
}

/// Plans adaptive clearing of the operation's selected regions.
pub fn plan(a: &Adaptive, ctx: &Context) -> Result<Plan, StrategyError> {
    plan_with_report(a, ctx).map(|(p, _)| p)
}

/// [`plan`], with what the plan did beside its chains.
pub fn plan_with_report(a: &Adaptive, ctx: &Context) -> Result<(Plan, Report), StrategyError> {
    let op = ctx.op_pointer.as_str();
    let axis = fixed_axis(&ctx.tool_axis, op)?;
    let d = flat_end_mill(ctx, "adaptive")?;
    let r = d / 2.0;
    let err =
        |code, field: &str, msg: String| Err(StrategyError::new(code, format!("{op}{field}"), msg));
    let base = pocket::centre_inset(ctx, d);
    let at = format!("{op}/kind/adaptive");
    let planner = Planner::new(a, d, base, ctx.tool.ramp_limit() >= 90.0, &at)?;
    let target = planner.target;

    let h = ctx.heights;
    let top = h.top.unwrap_or(ctx.stock.max.z);
    let Some(bottom) = h.bottom else {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            "required: a 2D drawing has no depth of its own".to_owned(),
        );
    };
    let bottom = bottom + h.allowance_z.unwrap_or(0.0);
    if !(top.is_finite() && bottom.is_finite()) || bottom >= top - EPS {
        return err(
            code::INVALID_VALUE,
            "/heights/bottom",
            format!("{bottom} (with allowance_z) is not below the top {top}"),
        );
    }
    let flute_note = crate::flute_depth(ctx, "the pocket", top - bottom, crate::Walls::Vertical)?;
    let step = h.step_down.unwrap_or(DEFAULT_STEP_DOWN * d);
    if !(step.is_finite() && step > 0.0) {
        return err(
            code::INVALID_VALUE,
            "/heights/step_down",
            format!("{step} must be above 0"),
        );
    }
    let n = ((top - bottom) / step - EPS).ceil().max(1.0);
    if !(n.is_finite() && n <= MAX_LEVELS as f64) {
        return err(
            code::TOO_LARGE,
            "/heights/step_down",
            format!("more than {MAX_LEVELS} levels"),
        );
    }
    let n = n as usize;
    let levels: Vec<f64> = (1..=n)
        .map(|k| {
            if k == n {
                bottom
            } else {
                top - (top - bottom) * (k as f64 / n as f64)
            }
        })
        .collect();

    let geo = |ri: usize, e: String| {
        StrategyError::new(
            code::INVALID_VALUE,
            format!("{op}/geometry"),
            format!("region {ri}: {e}"),
        )
    };
    let fail =
        |ri: usize, f: Fail| planner.error(f, op, &at, &format!("region {ri}"), ctx.tool.number);

    let regions = planar::selected_regions(ctx, &ctx.select)?;
    let mut report = Report::default();
    let mut diagnostics = Vec::new();
    diagnostics.extend(flute_note);
    let mut plans: Vec<RegionPlan> = Vec::new();
    for (ri, region) in regions.iter().enumerate() {
        ctx.checkpoint()?;
        let Some(zone) = pocket::zone(ctx, region, ri, base, d, &mut diagnostics)? else {
            continue;
        };
        // What the round tool cannot reach, as `pocket` reports it.
        let allowance = h.allowance_xy.unwrap_or(0.0);
        let target_area = if allowance > 0.0 {
            region
                .offset(-allowance, OffsetLimits::default())
                .map_err(|e| geo(ri, e.to_string()))?
        } else {
            vec![region.clone()]
        };
        let reached = rest::opening(&target_area, r).map_err(|e| geo(ri, e.to_string()))?;
        let unreachable = rest::pieces(&target_area, &reached, r, &ctx.cancel)
            .map_err(|_| crate::cancelled(op))?;
        diagnostics.extend(rest::report(
            &unreachable,
            bottom,
            &format!("{op}/geometry"),
            &format!("of region {ri} the tool cannot reach, left uncut"),
        ));
        let Some(ground) = planner
            .ground(region, &zone, None, &ctx.cancel)
            .map_err(|f| fail(ri, f))?
        else {
            let b = region.bbox();
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                code: code::ENGAGEMENT_LIMITED,
                pointer: at.clone(),
                message: format!(
                    "region {ri} ({} to {}) leaves the tool no room for a pass with a corner \
                     radius of {} mm; it is not cut",
                    b.min, b.max, a.corner_radius
                ),
                at: None,
            });
            continue;
        };
        diagnostics.extend(corner_notes(
            &ground.corners,
            ri,
            a.corner_radius,
            bottom,
            &at,
        ));
        report
            .corners
            .extend(ground.corners.iter().map(|&(p, area)| (ri, p, area)));
        let mut materials: Vec<Vec<Region>> = Vec::new();
        let mut of_level = Vec::with_capacity(levels.len());
        for &z in &levels {
            ctx.checkpoint()?;
            let material = pocket::material_at(ctx, axis, region, z, &at)?;
            let k = materials
                .iter()
                .position(|known| *known == material)
                .unwrap_or_else(|| {
                    materials.push(material);
                    materials.len() - 1
                });
            of_level.push(k);
        }
        plans.push(RegionPlan {
            ri,
            ground,
            materials,
            of_level,
        });
    }

    // Every distinct level of every region, side by side; the results in order.
    let jobs: Vec<(usize, usize)> = plans
        .iter()
        .enumerate()
        .flat_map(|(pi, p)| (0..p.materials.len()).map(move |mi| (pi, mi)))
        .collect();
    let results = par::map_until(
        &jobs,
        |&(pi, mi)| {
            let (Some(p), Some(material)) = (
                plans.get(pi),
                plans.get(pi).and_then(|p| p.materials.get(mi)),
            ) else {
                return Err(Fail::Geom("a level without its region".to_owned()));
            };
            planner.clear(&p.ground, material, &ctx.cancel)
        },
        Result::is_err,
    );
    let mut done: Vec<Vec<LevelPlan>> = plans.iter().map(|_| Vec::new()).collect();
    for (&(pi, _), result) in jobs.iter().zip(results) {
        let ri = plans.get(pi).map_or(0, |p| p.ri);
        let plan = match result {
            Some(Ok(plan)) => plan,
            Some(Err(f)) => return Err(fail(ri, f)),
            // Left out after an earlier level stopped; that level's error was returned above.
            None => return Err(crate::cancelled(op)),
        };
        if let Some(d) = done.get_mut(pi) {
            d.push(plan);
        }
    }

    let top0 = ctx.stock.max.z.max(top);
    let mut chains = Vec::new();
    let mut points = 0usize;
    let mut at_min: (usize, Option<Vec3>) = (0, None);
    let mut at_max: (usize, Option<Vec3>) = (0, None);
    for (p, level_plans) in plans.iter().zip(&done) {
        let mut prev: Option<(usize, f64)> = None;
        // The levels a piece of leftover stands on, by the plan it comes from.
        let mut left_levels: Vec<Vec<f64>> = level_plans.iter().map(|_| Vec::new()).collect();
        for (&z, &mi) in levels.iter().zip(&p.of_level) {
            let Some(lp) = level_plans.get(mi) else {
                continue;
            };
            // Above an entry stands what the level before left there: its floor when it was
            // planned on the same material (the same places were cut), else the top.
            let material_top = match prev {
                Some((before, zb)) if before == mi => zb,
                _ => top0,
            };
            for c in &lp.chains {
                points = points.saturating_add(c.track.pts.len());
                if points > MAX_POINTS {
                    return err(
                        code::TOO_LARGE,
                        "/geometry",
                        format!("more than {MAX_POINTS} points"),
                    );
                }
                chains.push(lift(c, z, material_top, p.ri));
            }
            for (tally, bound) in [(&mut at_min, &lp.at_min), (&mut at_max, &lp.at_max)] {
                tally.0 = tally.0.saturating_add(bound.0);
                if tally.1.is_none() {
                    tally.1 = bound.1.map(|q| Vec3::new(q.x, q.y, z));
                }
            }
            report.max_engagement_deg = report
                .max_engagement_deg
                .max(lp.max_engagement.to_degrees());
            report.loops += lp.loops;
            report.plunges += lp.plunges;
            report.links.extend(lp.links.iter().map(|moves| Link {
                z,
                moves: moves.clone(),
            }));
            report.bridges.extend(lp.bridges.iter().map(|moves| Link {
                z,
                moves: moves.clone(),
            }));
            report.left.extend(lp.left.iter().map(|&(at, area)| Left {
                region: p.ri,
                z,
                at,
                area,
            }));
            if let Some(l) = left_levels.get_mut(mi) {
                l.push(z);
            }
            if !lp.chains.is_empty() {
                prev = Some((mi, z));
            }
        }
        for (lp, zs) in level_plans.iter().zip(&left_levels) {
            diagnostics.extend(left_note(&lp.left, zs, p.ri, target, &at));
        }
    }
    diagnostics.extend(scale_notes(at_min, at_max, &at));
    if chains.is_empty() {
        return err(
            code::NOTHING_TO_CUT,
            "/geometry",
            "no region of the selection holds material the tool can cut within the engagement \
             target"
                .to_owned(),
        );
    }
    Ok((
        Plan {
            toolpath: Toolpath {
                axis,
                chains,
                reorder: true,
                links: Vec::new(),
            },
            diagnostics,
        },
        report,
    ))
}

/// The chain `c` at height `z`.
pub(crate) fn lift(c: &Chain2, z: f64, material_top: f64, group: usize) -> Chain {
    let points: Vec<Vec3> = c.track.pts.iter().map(|p| Vec3::new(p.x, p.y, z)).collect();
    let bends: Vec<Bend> = if c.track.bends.iter().all(|b| *b == Bend2::Straight) {
        Vec::new()
    } else {
        c.track
            .bends
            .iter()
            .map(|b| match *b {
                Bend2::Straight => Bend::Straight,
                Bend2::Arc { center, ccw } => Bend::Arc {
                    center: Vec3::new(center.x, center.y, z),
                    ccw,
                },
            })
            .collect()
    };
    let feed_scale = if c.scales.len() + 1 == points.len() {
        c.scales.clone()
    } else {
        Vec::new()
    };
    Chain {
        points,
        bends,
        material_top,
        enters_material: c.enters,
        dwell: None,
        group,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0, 0.0],
        line_room: [0.0, 0.0],
        feed_scale,
        power: Vec::new(),
    }
}

/// At most this many pieces of leftover are reported one by one per level plan.
const MAX_LEFT_REPORTED: usize = 20;

/// The warnings for the reachable material a level plan left, on the levels `zs`.
fn left_note(
    left: &[(Vec2, f64)],
    zs: &[f64],
    ri: usize,
    target: f64,
    at: &str,
) -> Vec<Diagnostic> {
    let (Some(first), Some(last)) = (zs.first(), zs.last()) else {
        return Vec::new();
    };
    let mm = crate::engrave::mm;
    let heights = if zs.len() == 1 {
        format!("at z = {}", mm(*first))
    } else {
        format!(
            "on {} levels from z = {} to {}",
            zs.len(),
            mm(*first),
            mm(*last)
        )
    };
    let big: Vec<&(Vec2, f64)> = left.iter().filter(|p| p.1 > rest::MIN_AREA).collect();
    let mut out: Vec<Diagnostic> = big
        .iter()
        .take(MAX_LEFT_REPORTED)
        .map(|(p, area)| Diagnostic {
            severity: Severity::Warning,
            code: code::ENGAGEMENT_LIMITED,
            pointer: at.to_owned(),
            message: format!(
                "about {area:.2} mm² of region {ri} near {} {heights} is left uncut: the tool \
                 reaches it, but not within the engagement target of {target}° (a place without \
                 room for a loop)",
                crate::place(*p)
            ),
            at: Some(Vec3::new(p.x, p.y, *last)),
        })
        .collect();
    if big.len() > MAX_LEFT_REPORTED {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::ENGAGEMENT_LIMITED,
            pointer: at.to_owned(),
            message: format!(
                "{} more such places of region {ri} {heights}",
                big.len() - MAX_LEFT_REPORTED
            ),
            at: None,
        });
    }
    out
}

/// The notes for what the walls' corner radius leaves in the corners of region `ri`.
fn corner_notes(
    corners: &[(Vec2, f64)],
    ri: usize,
    radius: f64,
    z: f64,
    at: &str,
) -> Vec<Diagnostic> {
    let big: Vec<&(Vec2, f64)> = corners.iter().filter(|p| p.1 > rest::MIN_AREA).collect();
    let note = |message: String, p: Option<Vec2>| Diagnostic {
        severity: Severity::Info,
        code: code::ENGAGEMENT_LIMITED,
        pointer: at.to_owned(),
        message,
        at: p.map(|p| Vec3::new(p.x, p.y, z)),
    };
    let mut out: Vec<Diagnostic> = big
        .iter()
        .take(MAX_LEFT_REPORTED)
        .map(|(p, area)| {
            note(
                format!(
                    "about {area:.2} mm² of region {ri} near {} stays in a corner on every \
                     level: the pass along the walls keeps a corner radius of {radius} mm, since \
                     a sharper turn cannot be cut within an engagement target",
                    crate::place(*p)
                ),
                Some(*p),
            )
        })
        .collect();
    if big.len() > MAX_LEFT_REPORTED {
        out.push(note(
            format!(
                "{} more such corners of region {ri}",
                big.len() - MAX_LEFT_REPORTED
            ),
            None,
        ));
    }
    out
}

/// The diagnostics for the moves a bound of feed modulation's scale binds.
pub(crate) fn scale_notes(
    at_min: (usize, Option<Vec3>),
    at_max: (usize, Option<Vec3>),
    at: &str,
) -> Vec<Diagnostic> {
    let place = |p: Option<Vec3>| {
        p.map_or_else(String::new, |p| {
            let r = |x: f64| (x * 1000.0).round() / 1000.0;
            format!(", the first from ({}, {}, {})", r(p.x), r(p.y), r(p.z))
        })
    };
    let pointer = format!("{at}/feed_modulation");
    let mut out = Vec::new();
    if at_min.0 > 0 {
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::FEED_SCALE_BOUND,
            pointer: pointer.clone(),
            message: format!(
                "feed modulation: {} moves would need less than {} times the cut feed for the \
                 nominal chip load; they run at {} times it and cut a larger chip{}",
                at_min.0,
                feed::MIN_SCALE,
                feed::MIN_SCALE,
                place(at_min.1)
            ),
            at: None,
        });
    }
    if at_max.0 > 0 {
        out.push(Diagnostic {
            severity: Severity::Info,
            code: code::FEED_SCALE_BOUND,
            pointer,
            message: format!(
                "feed modulation: {} moves engage little or no material (loops run mostly in \
                 cleared space); they run at {} times the cut feed, the most feed modulation \
                 allows{}",
                at_max.0,
                feed::MAX_SCALE,
                place(at_max.1)
            ),
            at: None,
        });
    }
    out
}
