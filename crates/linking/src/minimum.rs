//! Keep-down rapids: `retract: minimum` and the descents of its setup (architecture §3, D121).
//!
//! Source: the oracle's rapid rule (docs/oracle.md §2 step 3): a rapid is swept over the
//! axis-aligned box its start and end span (the "dog-leg" of controllers that move each axis
//! on its own), at the lower of its two heights; under the keep-down policy the tool is grown
//! by the clearance `c` in every direction and lowered by it. The material's height over a box
//! comes from the bounded heightfield of the in-process material (`material::Heightfield`,
//! the Z-map of Choi and Jerard, with a bound per cell that no material anywhere in the cell
//! passes).
//!
//! A rapid at height `h` over a box is clear when `h` is at least `c` plus [`MARGIN`] plus the
//! heightfield's tolerance above the highest bound of the cells that the box, grown by the
//! tool's reach and `c`, meets, and above the top of every fixture that the grown box meets
//! ([`KeepDownRapids::need`]). The reach is the wider of the cutter's and the shank's radius;
//! each holder section is a part of its own, with its radius and its height above the tip
//! ([`body`]): it clears what stands within its radius and `c` by `c` from its bottom, which
//! a low rapid needs where it passes beside what a rapid at `safe_z` passes over. A tool
//! without holder data is of unknown width above its stickout (D123): its holder face stays
//! `c` and the margin above the setup's highest stock or fixture point. So is every part of a
//! holder that the holder data does not describe (D124). (The oracle sweeps only the holder
//! sections a tool states, M6.21; linking keeps the rest clear by this rule.)
//! The heightfield is lowered by every chain once linking has linked it, so a lift sees what
//! the operation and the ones before it have cut. A material the engine cannot model is the
//! bare stock box: every rapid over the stock then keeps `c` from its top.
//!
//! `retract: minimum` (between two chains of an operation): the tool rises straight up to `h`,
//! crosses at `h` along one axis and then the other (the order whose two strips lie lower: each
//! leg is a dog-leg box of its own, a strip, never the whole box of a diagonal), and descends.
//! Where `h` would reach `safe_z`, the tool retracts fully as under `full`.
//!
//! In a setup that uses `minimum` (D121, Q2 (b)), every rapid of every operation is judged
//! under the keep-down policy, which sweeps descents grown too: each descent stops at least
//! [`KeepDownRapids::need`] over the disc of the tool's reach plus `c` around the chain's
//! start, and every traverse at `safe_z` must clear the material and the fixtures by `c`. A
//! `safe_z` that cannot is `invalid_value` at the setup's `clearance/plane/safe_z`, naming
//! what it is too close to (Q1 (a) for fixtures).

use pathcraft_geom::Aabb3;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;
use pathcraft_strategy::Chain;
use pathcraft_strategy::StrategyError;
use pathcraft_strategy::Toolpath;
use pathcraft_strategy::code;
use pathcraft_strategy::material::Cut;
use pathcraft_strategy::material::Heightfield;
use pathcraft_tool::Tool;

/// How much higher (mm) than the material's bound and the clearance a keep-down rapid stays,
/// besides the heightfield's own tolerance: the oracle's simulated stock against the
/// heightfield's cells, and the rounding of the written coordinates.
pub const MARGIN: f64 = 0.05;

/// Diagnostic: under `retract: minimum`, how many moves between cuts lift below `safe_z` and
/// how many retract fully, and why (an info, so that no full retract goes unexplained).
pub const MINIMUM_RETRACTS: &str = "minimum_retracts";

/// A fixture or other keep-out as the keep-down rapids see it: what it is, as messages name it
/// ("the fixture `vise`", "the body of rotary unit A"), and its box in the workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct KeepDownFixture {
    pub name: String,
    pub bbox: Aabb3,
}

/// The material and fixtures that the rapids of a setup under the keep-down policy keep their
/// clearance from (module note). The engine builds one per setup that uses `retract: minimum`
/// and passes it to every operation's linking in order ([`crate::link_keep_down`]), which
/// lowers its material by each chain.
#[derive(Debug, Clone)]
pub struct KeepDownRapids {
    /// The clearance `c` (mm) the oracle holds the rapids to.
    pub clearance: f64,
    /// The stock's box in the workpiece frame.
    pub stock: Aabb3,
    /// The material as a bounded heightfield; `None`: the bare stock box (its top everywhere
    /// over it).
    pub material: Option<Heightfield>,
    /// The setup's fixtures.
    pub fixtures: Vec<KeepDownFixture>,
    /// JSON pointer of the setup (for `safe_z` errors).
    pub setup_pointer: String,
    /// The command's cancellation token, checked once per chain.
    pub cancel: Cancel,
    /// Why the material stopped following the cuts, if it did (the first reason): it then
    /// holds more material than is left, never less.
    pub stopped: Option<String>,
    /// Whether the operation being linked keeps the tool down after its last chain: the next
    /// operation also uses `retract: minimum` with the same tool, and its first lift starts
    /// there. Set by the caller per operation.
    pub hold_end: bool,
}

/// What a keep-down rapid must clear.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Need {
    /// The lowest height the tool's tip may be at (mm).
    pub z: f64,
    /// What sets it: the material or a fixture, and its top.
    pub what: Obstacle,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Obstacle {
    /// Nothing within reach.
    Nothing,
    Material {
        top: f64,
    },
    Fixture {
        name: String,
        top: f64,
    },
}

impl Obstacle {
    pub(crate) fn describe(&self) -> String {
        match self {
            Obstacle::Nothing => "nothing".to_owned(),
            Obstacle::Material { top } => format!("the material, whose top there is {top:.3}"),
            Obstacle::Fixture { name, top } => {
                format!("{name}, whose top is {top:.3}")
            }
        }
    }
}

impl KeepDownRapids {
    /// The margin above the clearance: [`MARGIN`] and the heightfield's tolerance.
    pub fn margin(&self) -> f64 {
        MARGIN + self.material.as_ref().map_or(0.0, Heightfield::tol)
    }

    /// The highest the material may stand over the box from `lo` to `hi`, if any material is
    /// there.
    fn material_over(&self, lo: Vec2, hi: Vec2) -> Option<f64> {
        let s = self.stock;
        let meets = lo.x <= s.max.x && hi.x >= s.min.x && lo.y <= s.max.y && hi.y >= s.min.y;
        if !meets {
            return None;
        }
        match &self.material {
            // Bounds never pass the stock's top; a box beyond the grid is the stock's bottom.
            Some(h) => h
                .bound_in_box(lo, hi)
                .map(|b| b.min(s.max.z))
                .or(Some(s.max.z)),
            None => Some(s.max.z),
        }
    }

    /// The lowest height a keep-down rapid over the box from `a` to `b` (its dog-leg box) may
    /// travel at, for a tool of `body`, and what sets it: the highest of what each part of the
    /// body needs (what stands within the part's radius and `c` of the box, plus `c`, the
    /// margin, less the part's height above the tip).
    pub(crate) fn need(&self, a: Vec2, b: Vec2, body: &Body) -> Need {
        let mut need = Need {
            z: f64::NEG_INFINITY,
            what: Obstacle::Nothing,
        };
        for part in &body.parts {
            let (top, what) = self.top_near(a, b, part.radius);
            let z = top + self.clearance + self.margin() - part.above_tip;
            if z > need.z {
                need = Need { z, what };
            }
        }
        need
    }

    /// The highest that the material or a fixture stands within `radius` and `c` of the box
    /// from `a` to `b`, and what it is.
    fn top_near(&self, a: Vec2, b: Vec2, radius: f64) -> (f64, Obstacle) {
        // A part of unknown width (D123) meets everything: the stock's top and every fixture.
        if !radius.is_finite() {
            let mut top = self.stock.max.z;
            let mut what = Obstacle::Material { top };
            for f in &self.fixtures {
                if f.bbox.max.z > top {
                    top = f.bbox.max.z;
                    what = Obstacle::Fixture {
                        name: f.name.clone(),
                        top,
                    };
                }
            }
            return (top, what);
        }
        let g = radius + self.clearance;
        let lo = Vec2::new(a.x.min(b.x) - g, a.y.min(b.y) - g);
        let hi = Vec2::new(a.x.max(b.x) + g, a.y.max(b.y) + g);
        let mut what = Obstacle::Nothing;
        let mut top = f64::NEG_INFINITY;
        if let Some(m) = self.material_over(lo, hi) {
            top = m;
            what = Obstacle::Material { top: m };
        }
        for f in &self.fixtures {
            let fb = f.bbox;
            let meets =
                lo.x <= fb.max.x && hi.x >= fb.min.x && lo.y <= fb.max.y && hi.y >= fb.min.y;
            if meets && fb.max.z > top {
                top = fb.max.z;
                what = Obstacle::Fixture {
                    name: f.name.clone(),
                    top: fb.max.z,
                };
            }
        }
        (top, what)
    }

    /// The highest anything stands that a rapid anywhere could meet: the stock's top and the
    /// fixtures' tops. A rapid of a tool of `body` at least the clearance and margin above it,
    /// raised by how far below the tip the body's lowest part reaches (never: parts sit at or
    /// above the tip), needs no search.
    pub(crate) fn ceiling(&self, body: &Body) -> f64 {
        let below = body.parts.iter().map(|p| -p.above_tip).fold(0.0, f64::max);
        self.fixtures
            .iter()
            .map(|f| f.bbox.max.z)
            .fold(self.stock.max.z, f64::max)
            + below
    }

    /// Lowers the material by `chain`, cut by `tool` (the operation at `op_pointer`). A cut the
    /// heightfield cannot take stops it following the cuts (it keeps more material than is
    /// left, which only lifts the rapids higher), with the reason kept for an info.
    pub(crate) fn cut(
        &mut self,
        chain: &Chain,
        tool: &Tool,
        toolpath: &Toolpath,
        op_pointer: &str,
    ) {
        let Some(field) = self.material.as_mut() else {
            return;
        };
        if self.stopped.is_some() {
            return;
        }
        let cut = Cut {
            op_pointer: op_pointer.to_owned(),
            tool: tool.clone(),
            toolpath: Toolpath {
                axis: toolpath.axis,
                chains: vec![chain.clone()],
                reorder: false,
                links: Vec::new(),
            },
        };
        if let Err(e) = field.cut(&cut) {
            self.stopped = Some(format!("{} ({})", e.message, e.code));
        }
    }

    /// `cancelled` at `pointer` once the command's token is set.
    pub(crate) fn checkpoint(&self, pointer: &str) -> Result<(), StrategyError> {
        pathcraft_strategy::checkpoint(&self.cancel, pointer)
    }
}

/// A part of the tool as the keep-down rapids see it: a cylinder of `radius` (mm) whose bottom
/// lies `above_tip` (mm) above the tip, reaching up from there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPart {
    pub radius: f64,
    pub above_tip: f64,
}

/// The most parts a [`Body`] has, the cutter and shank among them: more holder sections merge.
pub const MAX_PARTS: usize = 8;

/// The tool as the keep-down rapids see it ([`body`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub parts: Vec<BodyPart>,
}

/// The tool's body for the keep-down rapids: the cutter and shank from the tip (the wider of
/// the two), and each holder section from its bottom (`z0`) with its wider radius. Low rapids
/// pass beside fixtures and material that a rapid at `safe_z` passes over, so the holder must
/// clear them too: a part clears what stands within its radius and `c` by `c` (Q1 (a)). A
/// section whose numbers are not finite counts from the tip with the widest finite radius of
/// the tool (a tool's data is checked when it loads; this only keeps such a section on the
/// safe side).
///
/// A tool without holder data is of unknown width above its stickout (the owner, D123): its
/// holder may be as wide as anything, so the part from the stickout up has an infinite radius,
/// and a low rapid keeps the holder face (tip + stickout) `c` and the margin above the setup's
/// highest stock or fixture point. Refusing `minimum` for such a tool was rejected.
///
/// The same holds for the parts of the holder that a tool's holder data does not describe
/// (the owner, D124): from the stickout to the first section's `z0`, a gap between sections
/// (one's `z1` below the next one's `z0`), and above the last section's `z1` (the data has no
/// mark for a top that is the spindle nose). The body's last part is of infinite radius from
/// the lowest such height, which makes every part above it redundant; sections from there up
/// are dropped. Refusing such data and keeping the cutter's reach there were rejected.
pub fn body(tool: &Tool) -> Body {
    let reach = tool
        .cutter
        .diameter()
        .max(tool.shank_d)
        .max(tool.effective_diameter())
        / 2.0;
    let mut parts = vec![BodyPart {
        radius: reach,
        above_tip: 0.0,
    }];
    let stickout = if tool.stickout.is_finite() {
        tool.stickout.max(0.0)
    } else {
        0.0
    };
    let widest = tool
        .holder
        .iter()
        .map(|h| h.d0.max(h.d1) / 2.0)
        .filter(|r| r.is_finite())
        .fold(reach, f64::max);
    // The lowest height from the stickout up that no section describes (D123, D124): the
    // described part grows while the next section starts at or below its top.
    let mut described: Vec<(f64, f64)> = tool
        .holder
        .iter()
        .filter(|h| h.z0.is_finite() && h.z1.is_finite() && h.z1 > h.z0)
        .map(|h| (h.z0, h.z1))
        .collect();
    described.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut unknown = stickout;
    for (z0, z1) in described {
        if z0 > unknown {
            break;
        }
        unknown = unknown.max(z1);
    }
    let mut sections: Vec<BodyPart> = tool
        .holder
        .iter()
        .map(|h| {
            let radius = h.d0.max(h.d1) / 2.0;
            let ok = radius.is_finite() && h.z0.is_finite();
            BodyPart {
                radius: if ok { radius } else { widest },
                above_tip: if ok { h.z0.max(0.0) } else { 0.0 },
            }
        })
        .filter(|s| s.above_tip < unknown)
        .collect();
    sections.sort_by(|a, b| a.above_tip.total_cmp(&b.above_tip));
    // A part no wider than one below it needs no more than that one does (what stands within
    // its radius stands within the lower one's, and it is higher): only wider ones count.
    for s in sections {
        if parts.last().is_none_or(|l| s.radius > l.radius) {
            parts.push(s);
        }
    }
    // Each part costs a search of the heightfield per rapid: past MAX_PARTS, consecutive parts
    // merge into one as low as the lowest and as wide as the widest of them, which needs at
    // least what each of them does. The part of unknown width stays apart (merged, it would
    // reach down to the lowest of its chunk); it is the last one.
    let finite = MAX_PARTS - 1;
    if parts.len() > finite {
        let per = parts.len().div_ceil(finite);
        parts = parts
            .chunks(per)
            .filter_map(|c| {
                let low = c.iter().map(|p| p.above_tip).reduce(f64::min)?;
                let wide = c.iter().map(|p| p.radius).reduce(f64::max)?;
                Some(BodyPart {
                    radius: wide,
                    above_tip: low,
                })
            })
            .collect();
    }
    parts.push(BodyPart {
        radius: f64::INFINITY,
        above_tip: unknown,
    });
    Body { parts }
}

/// `invalid_value` at the setup's `safe_z`: it lies below `need`, the height a keep-down rapid
/// or descent there must keep.
pub(crate) fn safe_too_low(k: &KeepDownRapids, safe: f64, need: &Need, at: &str) -> StrategyError {
    StrategyError::new(
        code::INVALID_VALUE,
        format!("{}/clearance/plane/safe_z", k.setup_pointer),
        format!(
            "safe_z {safe} is too low for the keep-down rapids of `retract: minimum` {at}: a rapid \
             there keeps {} mm from {} plus a margin of {:.3} mm, so it may not pass below \
             {:.3}; raise safe_z to at least that",
            k.clearance,
            need.what.describe(),
            k.margin(),
            need.z
        ),
    )
}

#[cfg(test)]
#[path = "minimum_tests.rs"]
mod tests;
