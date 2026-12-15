//! The keep-down rapids of a setup that uses `retract: minimum` (M2h.16, D121; architecture §3).
//!
//! Such a setup's program is judged under the oracle's keep-down rapid policy with the owner's
//! clearance (`rapid_keep_down_min_mm`, read from the oracle's tolerances as the generator's
//! input, never changed here), and every operation of it is linked with one
//! [`KeepDownRapids`]: the setup's stock as a bounded heightfield, lowered by each chain as it
//! is linked (`pathcraft_linking::minimum`), and its fixtures. Every other setup keeps the
//! strict policy and links as before.

use crate::CommandError;
use crate::Diagnostic;
use crate::Severity;
use crate::code;
use crate::load::Loaded;
use pathcraft_geom::Cancel;
use pathcraft_geom::UnitVec3;
use pathcraft_ir::SpindleDir;
use pathcraft_job::FixtureFrame;
use pathcraft_job::Operation;
use pathcraft_job::Retract;
use pathcraft_job::Setup;
use pathcraft_linking::KeepDownFixture;
use pathcraft_linking::KeepDownRapids;
use pathcraft_linking::keep_out::KeepOut;
use pathcraft_strategy::SetupContext;
use pathcraft_strategy::material::InProcess;

/// Diagnostic: the setup's material could not be modelled for its keep-down rapids, which then
/// keep their clearance from the stock box's top (an info).
pub const KEEP_DOWN_MATERIAL: &str = "keep_down_material";

/// The heightfield's tolerance (mm): a cell's top at most this above the true top.
const HEIGHT_TOL: f64 = pathcraft_strategy::rest3d::HEIGHT_TOL;
/// Cells per tool radius of the smallest tool, and the cell sizes allowed (mm).
const CELLS_PER_RADIUS: f64 = 4.0;
const MIN_CELL: f64 = 0.05;
const MAX_CELL: f64 = 0.5;
/// How often the cells double before the material is the bare stock box.
const TRIES: usize = 8;

/// Whether a setup's program is linked and judged under the keep-down policy: an enabled
/// operation of it uses `retract: minimum`.
pub(crate) fn uses_minimum(setup: &Setup) -> bool {
    setup
        .operations
        .iter()
        .any(|o| o.enabled && o.linking.retract == Retract::Minimum)
}

/// Whether a setup is linked, posted and judged with keep-down rapids: it [`uses_minimum`] and
/// is neither a laser setup (its head has rapids of its own) nor a rotary one (its operations
/// link in their own frames). The one test that linking, the post and the oracle's rapid policy
/// share.
pub(crate) fn is_keep_down(setup: &Setup) -> bool {
    !crate::laser::is_laser_setup(setup)
        && !matches!(setup.workholding, pathcraft_job::Workholding::Rotary { .. })
        && uses_minimum(setup)
}

/// The spindle speed and direction an operation runs at: the engine starts the spindle (with
/// its spin-up dwell) before an operation whose spindle differs from the one before it.
pub(crate) fn spindle(op: &Operation) -> (f64, SpindleDir) {
    (op.feeds.rpm, SpindleDir::Cw)
}

/// The owner's keep-down clearance (mm).
pub(crate) fn clearance() -> Result<f64, CommandError> {
    pathcraft_oracle::Tolerances::owner()
        .map(|t| t.rapid_keep_down_min_mm)
        .map_err(|e| CommandError::new(code::INVALID_TOOLPATH, format!("oracle tolerances: {e}")))
}

/// The keep-down rapids of setup `setup_index` (which [`uses_minimum`]), before its first
/// operation: its stock as a bounded heightfield with cells a quarter of the smallest tool's
/// radius (between 0.05 and 0.5 mm, doubled while the grid is too large), its workpiece-frame
/// fixtures, and `fixed`: the keep-outs that stay put (machine-frame fixtures and mounted rotary
/// units' bodies, in WCS terms). A stock no grid fits is the bare stock box, with an info.
pub(crate) fn rapids(
    loaded: &Loaded,
    setup_index: usize,
    first: &SetupContext,
    fixed: &[KeepOut],
    cancel: &Cancel,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<KeepDownRapids, CommandError> {
    let job = &loaded.job;
    let setup = job.setups.get(setup_index);
    let radius = setup
        .into_iter()
        .flat_map(|s| &s.operations)
        .filter(|o| o.enabled)
        .filter_map(|o| job.tool(&o.tool))
        .map(|t| t.tool.effective_diameter() / 2.0)
        .filter(|r| r.is_finite() && *r > 0.0)
        .fold(f64::INFINITY, f64::min);
    let mut cell = if radius.is_finite() {
        (radius / CELLS_PER_RADIUS).clamp(MIN_CELL, MAX_CELL)
    } else {
        MAX_CELL
    };
    let ip = InProcess::new(first.setup_pointer.clone(), first.stock, Vec::new());
    let mut material = None;
    let mut why = String::new();
    for _ in 0..TRIES {
        match ip.heightfield_bounded(UnitVec3::Z, cell, HEIGHT_TOL) {
            Ok(h) => {
                material = Some(h);
                break;
            }
            Err(e) if e.code == code::TOO_LARGE => {
                why = e.message;
                cell *= 2.0;
            }
            Err(e) => {
                why = e.message;
                break;
            }
        }
    }
    if material.is_none() {
        diagnostics.push(Diagnostic::new(
            Severity::Info,
            KEEP_DOWN_MATERIAL,
            format!(
                "the setup's material cannot be modelled for the keep-down rapids of `retract: \
                 minimum` ({why}); every rapid keeps its clearance from the stock's top instead"
            ),
            Some(loaded.locate(&format!("/setups/{setup_index}/stock"))),
        ));
    }
    // The workpiece-frame fixtures, in the order `setup_clearance` placed them (it skips the
    // machine-frame ones), then every keep-out that stays put: machine-frame fixtures and mounted
    // rotary units' bodies, already in WCS terms (`keep_outs::machine_keep_outs`).
    let workpiece = setup
        .into_iter()
        .flat_map(|s| s.fixtures.iter().enumerate())
        .filter(|(_, f)| f.frame == FixtureFrame::Workpiece)
        .map(|(i, f)| {
            if f.name.is_empty() {
                format!("the fixture {i}")
            } else {
                format!("the fixture `{}`", f.name)
            }
        });
    let mut fixtures: Vec<KeepDownFixture> = workpiece
        .zip(&first.fixtures)
        .map(|(name, b)| KeepDownFixture { name, bbox: *b })
        .collect();
    fixtures.extend(fixed.iter().map(|k| KeepDownFixture {
        name: if k.name.starts_with("the ") {
            k.name.clone()
        } else {
            format!("the {}", k.name)
        },
        bbox: k.bounds,
    }));
    Ok(KeepDownRapids {
        clearance: clearance()?,
        stock: first.stock,
        material,
        fixtures,
        setup_pointer: first.setup_pointer.clone(),
        cancel: cancel.clone(),
        stopped: None,
        hold_end: false,
    })
}

/// Whether operation `j` of `setup` holds the tool down after its last cut for the next enabled
/// operation: both use `retract: minimum` with the same tool and the same spindle, so nothing
/// comes between them (no tool change, no spindle change and no spin-up dwell, which never run
/// with the tool in the cut).
pub(crate) fn holds_end(setup: &Setup, j: usize) -> bool {
    let Some(op) = setup.operations.get(j) else {
        return false;
    };
    let next = setup.operations.iter().skip(j + 1).find(|o| o.enabled);
    op.linking.retract == Retract::Minimum
        && next.is_some_and(|n| {
            n.linking.retract == Retract::Minimum && n.tool == op.tool && spindle(n) == spindle(op)
        })
}
