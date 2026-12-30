//! Rest machining of a 3D part: Z-level and drop-cutter passes limited to the material the
//! earlier operations of the setup left (the `rest` option of `zlevel` and `dropcutter`).
//!
//! Source: rest machining from a Z-map stock model, B. K. Choi, R. B. Jerard, "Sculptured
//! Surface Machining: Theory and Applications", Kluwer 1998, the chapters on cutting simulation
//! (the Z-map of the in-process stock, after R. O. Anderson, "Detecting and eliminating
//! collisions in NC machining", Computer-Aided Design 10(4), 1978) and on rough cutting (the
//! machining region of a level as the stock section minus the part section): a pass machines
//! only where the simulated stock stands above what the pass leaves. The leftover grown by the
//! tool's reach is the Minkowski sum of mathematical morphology (J. Serra, "Image Analysis and
//! Mathematical Morphology", Academic Press 1982, ch. II).
//!
//! The material is [`crate::material::InProcess`] (M4.2): the stock after the enabled
//! operations before this one in the setup, never less material than the stock has. Two views
//! of it are used, each built once per operation:
//!
//! * the **section** at each Z-level (`regions_at`), for `zlevel` (`zlevel::leftover`);
//! * a **bounded heightfield** on a grid of a quarter of the tool radius (at most
//!   [`MAX_CELL`]), whose cell centres decide where a raster cuts (`dropcutter::leftover`) and whose
//!   per-cell bounds give the height of the remaining material under a chain's entry and exit,
//!   so that rapids stop [`STANDOFF`] above it (architecture §3, rapid policy).
//!
//! With no enabled operation before it in the setup, `rest` is an **error** at the option, not
//! a warning: the material left is then the bare stock, so the option could change nothing,
//! while a rest pass is set up for a small tool with rest-sized steps; running it over the
//! whole stock would turn a short pass into a full rough with the wrong tool, and an option that
//! cannot take effect is an error (golden rule 2). Turning `rest` off asks for the full pass.

use crate::Context;
use crate::StrategyError;
use crate::code;
use crate::material::Heightfield;
use crate::material::InProcess;
use crate::material::MAX_CELLS;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;

/// The tolerance (mm) of the material's section at a level: it holds the true section and lies
/// at most this much outside it.
pub const SECTION_TOL: f64 = 0.05;
/// The tolerance (mm) of the heightfield's cell tops above the true top.
pub const HEIGHT_TOL: f64 = 0.02;
/// A Z-level rest pass leaves leftover it would reach by less than this (mm, radially): more
/// than the section's tolerance, which would otherwise make it trace every wall the earlier
/// operation finished at the same allowance. It roughs; what it leaves is finished later.
pub const REACH_MARGIN: f64 = 0.1;
/// A raster rest pass leaves leftover standing less than this (mm) above its cutter: more than
/// the heightfield's tolerance, so that a surface the earlier operation finished at the same
/// allowance (its cusps included, while they stay below this) is not passed over again.
pub const HEIGHT_MARGIN: f64 = 0.05;
/// The heightfield's cells are the tool radius over this, within [`MIN_CELL`] and [`MAX_CELL`].
const CELLS_PER_RADIUS: f64 = 4.0;
pub(crate) const MIN_CELL: f64 = 0.05;
pub(crate) const MAX_CELL: f64 = 0.5;
/// Rapids stop this far (mm) above the material (architecture §3; linking's standoff).
pub(crate) const STANDOFF: f64 = 1.0;

/// The material before a rest operation and its heightfield.
pub(crate) struct Rest<'a> {
    pub material: &'a InProcess,
    pub field: Heightfield,
    /// How far (mm) the material may stand proud of the true material where another index
    /// position cut it (`InProcess::carried_skin`); 0 on a table and where none did.
    pub skin: f64,
}

impl<'a> Rest<'a> {
    /// The material of `ctx` for a rest pass along `axis` with the option at `option` (a JSON
    /// pointer below the operation, e.g. `/kind/zlevel/rest`): an error without an earlier
    /// enabled operation in the setup, or when the heightfield would pass [`MAX_CELLS`].
    pub fn prepare(
        ctx: &'a Context,
        axis: UnitVec3,
        option: &str,
    ) -> Result<Rest<'a>, StrategyError> {
        let at = format!("{}{option}", ctx.op_pointer);
        // At an index position the earlier operations at every angle count: what the other
        // positions cut is carried (architecture §12.1, D174).
        let none = || {
            StrategyError::new(
                code::INVALID_VALUE,
                at.clone(),
                "rest machining cuts what the earlier operations of the setup left, and no \
                 enabled operation comes before this one; turn `rest` off to machine the \
                 whole stock, or enable the operation that comes first",
            )
        };
        let material = ctx.material.as_deref().ok_or_else(none)?;
        if !material.is_cut() {
            return Err(none());
        }
        let radius = ctx.tool.effective_diameter() / 2.0;
        let cell = cell_size(radius);
        let stock = material.stock();
        let size = stock.max.xy() - stock.min.xy();
        let cells = (size.x / cell).ceil().max(1.0) * (size.y / cell).ceil().max(1.0);
        if !(cells.is_finite() && cells <= MAX_CELLS as f64) {
            return Err(StrategyError::new(
                code::TOO_LARGE,
                at,
                format!(
                    "rest machining samples the material on cells of {} mm (a quarter of the \
                     tool radius, at least {MIN_CELL} mm); a stock of {} by {} mm needs more \
                     than {MAX_CELLS} of them: use a larger tool or a smaller stock",
                    num(cell),
                    num(size.x),
                    num(size.y)
                ),
            ));
        }
        let field = material.heightfield_bounded(axis, cell, HEIGHT_TOL)?;
        let skin = material.carried_skin()?;
        Ok(Rest {
            material,
            field,
            skin,
        })
    }

    /// The leftover a Z-level rest pass leaves radially: [`REACH_MARGIN`], and at least the
    /// skin of the material another index position cut, which is the model's and not there
    /// to be machined.
    pub fn reach_margin(&self) -> f64 {
        REACH_MARGIN.max(self.skin)
    }

    /// The highest the material may stand under a tool of radius `r` at `c` (never above the
    /// stock's top): a rapid descent there stops [`STANDOFF`] above it.
    pub fn top_under(&self, c: Vec2, r: f64) -> f64 {
        let top = self.material.stock().max.z;
        self.field.bound_in_disc(c, r).map_or(top, |b| b.min(top))
    }
}

/// The heightfield's cell size for a tool of radius `radius`.
pub(crate) fn cell_size(radius: f64) -> f64 {
    let c = radius / CELLS_PER_RADIUS;
    if c.is_finite() {
        c.clamp(MIN_CELL, MAX_CELL)
    } else {
        MAX_CELL
    }
}

fn num(x: f64) -> String {
    format!("{}", (x * 1000.0).round() / 1000.0)
}
