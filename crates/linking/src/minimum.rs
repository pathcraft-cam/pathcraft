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
//! ([`KeepDownRapids::need`]). The reach is the wider of the cutter's and the shank's radius.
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

/// A fixture as the keep-down rapids see it: its name (for messages) and its box in the
/// workpiece frame.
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
                format!("the fixture `{name}`, whose top is {top:.3}")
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
    /// travel at, for a tool of `reach` (its widest radius), and what sets it.
    pub(crate) fn need(&self, a: Vec2, b: Vec2, reach: f64) -> Need {
        let g = reach + self.clearance;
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
        Need {
            z: top + self.clearance + self.margin(),
            what,
        }
    }

    /// The highest anything stands that a rapid anywhere could meet: the stock's top and the
    /// fixtures' tops. A rapid at least the clearance and margin above it needs no search.
    pub(crate) fn ceiling(&self) -> f64 {
        self.fixtures
            .iter()
            .map(|f| f.bbox.max.z)
            .fold(self.stock.max.z, f64::max)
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

/// The widest radius of the tool the oracle sweeps: the cutter's or the shank's.
pub fn reach(tool: &Tool) -> f64 {
    tool.cutter
        .diameter()
        .max(tool.shank_d)
        .max(tool.effective_diameter())
        / 2.0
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
