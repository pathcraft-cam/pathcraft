//! The verification pipeline (docs/oracle.md §2): strict reading, forward kinematics, static
//! checks, simulation with the order-dependent checks, the exact part check, the comparison with
//! the part, and the report.

use crate::achievable;
use crate::arc::ArcPath;
use crate::engagement::Meter;
use crate::engagement::OpSpan;
use crate::engagement::PieceError;
use crate::exact::ExactPart;
use crate::fine::FineLog;
use crate::fixture::FixtureFrame;
use crate::fixture::Obstacle;
use crate::fixture::ToolColumn;
use crate::fk;
use crate::fk::PoseSegment;
use crate::focus::FocusInput;
use crate::heightmap::CellRect;
use crate::heightmap::FeedContact;
use crate::heightmap::Heightmap;
use crate::heightmap::RapidContact;
use crate::heightmap::RapidSweep;
use crate::heightmap::StockModel;
use crate::heightmap::Unsupported;
use crate::heightmap::part_surface;
use crate::heightmap::union_rect;
use crate::input::Clearance;
use crate::input::ProgramFile;
use crate::input::RapidPolicy;
use crate::input::Resolution;
use crate::input::StockShape;
use crate::input::VerifyInput;
use crate::laser::BurnPiece;
use crate::laser::LaserInput;
use crate::profile::CutterShape;
use crate::profile::ToolModel;
use crate::report::BLIND_SPOT;
use crate::report::Collector;
use crate::report::FileReport;
use crate::report::Finding;
use crate::report::Metrics;
use crate::report::Report;
use crate::report::Severity;
use crate::report::code;
use crate::rotary::Cylinder;
use crate::rotary::clearance_cylinder;
use crate::solid::first_open_edge;
use crate::thread::ThreadError;
use crate::thread::ThreadSpec;
use crate::thread_region::MillPath;
use crate::thread_region::RegionBudget;
use crate::thread_region::RegionLog;
use crate::thread_region::RegionRect;
use crate::thread_region::RegionStock;
use crate::thread_region::RegionStop;
use crate::tolerances::Tolerances;
use crate::tridexel::TriDexel;
use crate::turned::TurnedCache;
use crate::turning::JointLine;
use pathcraft_gcode as gcode;
use pathcraft_gcode::EventKind;
use pathcraft_gcode::FeedMode;
use pathcraft_gcode::Joints;
use pathcraft_gcode::Mode;
use pathcraft_gcode::SpindleDir;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Cells or items between two cancellation checkpoints in the comparison's long loops.
const CHECK_EVERY: usize = 4096;

/// Largest part mesh the oracle accepts (triangles).
pub const MAX_TRIANGLES: usize = 50_000_000;

/// Parser warnings whose meaning depends on controller configuration: `block` findings
/// (oracle.md §2 step 1). `W-AFTEREND` joins them because the words after the program end
/// were not read, so nothing about them is verified, and whether they run depends on the
/// sender and the controller (issue #230). `W-LIMIT` joins them because the warnings it hides
/// could be any of these.
const BLOCKING_WARNINGS: &[&str] = &[
    gcode::code::W_AFTEREND,
    gcode::code::W_G28,
    gcode::code::W_BLOCKDEL,
    gcode::code::W_NOUNITS,
    gcode::code::W_NOARCMODE,
    gcode::code::W_PATHCTL,
    gcode::code::W_LIMIT,
    // Laser mode only: M3's constant power burns while the machine stands still (§2b).
    gcode::code::W_LASERM3,
];

/// Verifies one program.
pub fn verify(gcode_text: &[u8], input: &VerifyInput) -> Report {
    verify_sequence(
        &[ProgramFile {
            name: "program".to_owned(),
            text: gcode_text.to_vec(),
            tool: None,
        }],
        input,
    )
}

/// Verifies the files of a split job in order on one stock model (oracle.md §1).
pub fn verify_sequence(files: &[ProgramFile], input: &VerifyInput) -> Report {
    verify_sequence_with_stock(files, input).0
}

/// [`verify_sequence`], also returning the final stock model (for simulation playback and
/// analytic tests); `None` when the stock could not be modelled.
pub fn verify_sequence_with_stock(
    files: &[ProgramFile],
    input: &VerifyInput,
) -> (Report, Option<Heightmap>) {
    match verify_sequence_cancellable(files, input, &Cancel::never()) {
        Ok(r) => r,
        // A token that is never set never stops the run; should it, the result is a failing
        // report, never a pass.
        Err(Cancelled) => {
            let mut col = Collector::default();
            col.push(Finding::new(
                code::CANCELLED,
                Severity::Block,
                "the verification stopped before its end",
            ));
            (finish(col, Vec::new(), empty_metrics(0.0)), None)
        }
    }
}

/// [`verify_sequence_with_stock`] that checks `cancel` as it goes: between the moves of the
/// simulation and within long ones, and within the comparison with the part. Once the token is
/// set it returns `Err(Cancelled)` at its next checkpoint, and never a report, so a part-way
/// verification can never read as a pass. An uncancelled run returns exactly what
/// [`verify_sequence_with_stock`] returns: a checkpoint only reads the token.
pub fn verify_sequence_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<(Report, Option<Heightmap>), Cancelled> {
    verify_operations_cancellable(files, input, None, cancel)
}

/// [`verify_sequence`] with a smaller work budget for the achievable surface of ball and
/// bull-nose cutters: the smaller of `work` and [`achievable::PROFILE_WORK_CAP`], so it can only
/// leave more cells without an achievable height (counted as `achievable_skipped_cells` and
/// judged against the target alone), never fewer. For the tests of the cap (oracle.md §3,
/// "Cost of the achievable surface"); a caller that wants a verdict uses [`verify_sequence`].
#[doc(hidden)]
pub fn verify_sequence_with_profile_work(
    files: &[ProgramFile],
    input: &VerifyInput,
    work: u64,
) -> Report {
    let work = work.min(achievable::PROFILE_WORK_CAP);
    match verify_run(files, input, None, &Cancel::never(), work, &[]) {
        Ok((r, _)) => r,
        Err(Cancelled) => {
            let mut col = Collector::default();
            col.push(Finding::new(
                code::CANCELLED,
                Severity::Block,
                "the verification stopped before its end",
            ));
            finish(col, Vec::new(), empty_metrics(0.0))
        }
    }
}

/// [`verify_sequence_cancellable`] that also measures the radial engagement of the cutting
/// moves (oracle.md §2 step 3c) and reports it per operation: `operations` names the lines
/// each operation wrote (an empty list still measures; every cutting move is then outside the
/// operations). The report gains its `engagement` section; nothing else in it changes, except
/// the findings the measurement itself adds (`engagement_over_target`, or `invalid_input` for
/// spans that are malformed).
pub fn verify_operations(
    files: &[ProgramFile],
    input: &VerifyInput,
    operations: &[OpSpan],
    cancel: &Cancel,
) -> Result<(Report, Option<Heightmap>), Cancelled> {
    verify_operations_cancellable(files, input, Some(operations), cancel)
}

fn verify_operations_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    operations: Option<&[OpSpan]>,
    cancel: &Cancel,
) -> Result<(Report, Option<Heightmap>), Cancelled> {
    verify_run(
        files,
        input,
        operations,
        cancel,
        achievable::PROFILE_WORK_CAP,
        &[],
    )
}

/// Verifies a program that cuts threads (oracle.md §2c): [`verify_operations`] with the part's
/// threads as data, which the thread region judges against where they decide (the mesh
/// elsewhere). A thread mill is judged without them too, against the mesh alone.
pub fn verify_threads(
    files: &[ProgramFile],
    input: &VerifyInput,
    operations: Option<&[OpSpan]>,
    threads: &[ThreadSpec],
    cancel: &Cancel,
) -> Result<(Report, Option<Heightmap>), Cancelled> {
    verify_run(
        files,
        input,
        operations,
        cancel,
        achievable::PROFILE_WORK_CAP,
        threads,
    )
}

/// The run behind every entry point; `profile_work` is the work budget of the achievable
/// surface of ball and bull-nose cutters ([`achievable::PROFILE_WORK_CAP`], or less in the
/// tests of the cap).
fn verify_run(
    files: &[ProgramFile],
    input: &VerifyInput,
    operations: Option<&[OpSpan]>,
    cancel: &Cancel,
    profile_work: u64,
    threads: &[ThreadSpec],
) -> Result<(Report, Option<Heightmap>), Cancelled> {
    verify_run_full(files, input, operations, cancel, profile_work, threads)
        .map(|(r, hm, _)| (r, hm))
}

/// [`verify_sequence_with_stock`] on a rotary setup: the report and the tri-dexel stock it
/// judged (M6.8, M6.10); `None` on a table setup. The last of [`tri_dexel_snapshots`] is this
/// stock, bit for bit.
pub fn verify_sequence_with_tri_dexel(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<(Report, Option<TriDexel>), Cancelled> {
    verify_run_full(
        files,
        input,
        None,
        cancel,
        achievable::PROFILE_WORK_CAP,
        &[],
    )
    .map(|(r, _, t)| (r, t))
}

/// [`verify_run`], also returning the tri-dexel stock of a rotary setup.
fn verify_run_full(
    files: &[ProgramFile],
    input: &VerifyInput,
    operations: Option<&[OpSpan]>,
    cancel: &Cancel,
    profile_work: u64,
    threads: &[ThreadSpec],
) -> Result<(Report, Option<Heightmap>, Option<TriDexel>), Cancelled> {
    cancel.check()?;
    let mut col = Collector::default();
    let tol = match Tolerances::owner() {
        Ok(t) => t,
        Err(e) => {
            col.push(Finding::new(code::INVALID_INPUT, Severity::Block, e));
            return Ok((finish(col, Vec::new(), empty_metrics(0.0)), None, None));
        }
    };
    // The controller's arc tolerance (D94): it cuts an arc as line segments up to this far
    // inside it, which the program text does not show, so a value above the gouge tolerance
    // could hide a gouge the verifier would report. Checked when the machine states it.
    if let Some(t) = input.dialect.arc_tolerance_mm {
        if !(t.is_finite() && t > 0.0) {
            col.push(Finding::new(
                code::INVALID_INPUT,
                Severity::Block,
                format!("the controller's arc tolerance {t} mm is not a finite value above 0"),
            ));
        } else if t > tol.gouge_mm {
            col.push(
                Finding::new(
                    code::ARC_TOLERANCE,
                    Severity::Block,
                    format!(
                        "the controller cuts arcs within {t} mm of them, more than the gouge tolerance {} mm: a cut arc could lie inside the part by more than the verifier allows",
                        tol.gouge_mm
                    ),
                )
                .value(t)
                .limit(tol.gouge_mm),
            );
        }
    }
    let mut run = Run::new(InputRef::Borrowed(input), &tol, &mut col, true, cancel);
    run.set_threads(threads, &mut col);
    if let Some(spans) = operations {
        match Meter::new(spans, files.len(), tol.engagement_over_target_deg) {
            // The engagement is measured on the heightmap (step 3c), which a rotary setup
            // does not have (M6.8, D68).
            Ok(_) if run.rotary.is_some() => col.push(Finding::new(
                code::UNSUPPORTED,
                Severity::Block,
                "the radial engagement of a rotary setup is not measured yet",
            )),
            Ok(m) => run.meter = Some(m),
            Err(e) => col.push(Finding::new(code::INVALID_INPUT, Severity::Block, e)),
        }
    }
    run.go()?;
    let mut file_reports = Vec::new();
    for (fi, file) in files.iter().enumerate() {
        let (removed, moves) = run.file(fi, file, &mut col);
        run.go()?;
        file_reports.push((file.name.clone(), removed, moves));
    }
    run.envelope_spans(&mut col);
    let metrics = run.compare(&mut col, profile_work)?;
    run.go()?;
    let engagement = run.meter.take().map(|m| {
        let (section, findings) = m.finish(metrics.cell_mm);
        for f in findings {
            col.push(f);
        }
        section
    });
    let motion = std::mem::take(&mut run.motion);
    let mut report = finish(col, file_reports, metrics);
    report.engagement = engagement;
    report.motion = motion;
    let tdx = run.rotary.map(|r| r.tdx);
    Ok((report, run.hm, tdx))
}

/// How the tri-dexel stock agreed with the heightmap over one run (oracle.md §3, M5.47).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StockAgreement {
    /// Cell size of both models (mm) and the tri-dexel's rays.
    pub cell: f64,
    pub rays: u64,
    /// Feed moves and rapids compared.
    pub feeds: u64,
    pub rapids: u64,
    /// Feed moves whose observations (contact, deepest, start height, shank, changed cells)
    /// differ, rapids whose contact differs, and the first difference.
    pub feed_mismatches: u64,
    pub rapid_mismatches: u64,
    pub first_mismatch: Option<String>,
    /// Cells whose final Z-ray top differs from the heightmap's height.
    pub top_mismatches: u64,
    /// Lattice points `(xᵢ, yⱼ, zₖ)` inside the stock box compared, and those whose X, Y and Z
    /// rays disagree about material there; the largest distance from such a point to the
    /// nearest end of a disagreeing ray (mm).
    pub lattice_points: u64,
    pub lattice_disagree: u64,
    pub lattice_worst_mm: f64,
    /// Removed volume as the heightmap counts it (the Z rays count the same), and along the X
    /// and Y rays (mm³).
    pub heightmap_mm3: f64,
    pub x_mm3: f64,
    pub y_mm3: f64,
    /// Set when the tri-dexel stock could not follow the run (its error).
    pub error: Option<String>,
}

/// The tri-dexel stock and its agreement so far.
#[derive(Clone)]
pub(crate) struct TriRun {
    model: TriDexel,
    agree: StockAgreement,
    /// The stock-model calls in run order, when [`sweep_log`] asks for them.
    log: Option<Vec<SweepMove>>,
}

/// One call of a run on its stock model, as [`sweep_log`] records it: a feed move's sweep
/// ([`Heightmap::cut`], [`TriDexel::cut`]) or a rapid's contact test (`rapid_contact`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SweepMove {
    Feed {
        cutter: CutterShape,
        seg: PoseSegment,
        grow: f64,
    },
    Rapid {
        cutter: CutterShape,
        seg: PoseSegment,
        sweep: RapidSweep,
        noise: f64,
    },
}

/// The stock models of a table setup before its run and every call the run made on them, in
/// order (M6.20, D93): replaying the calls on each model measures its sweep's run time alone,
/// without the checks around it. `oracle/examples/tridexel_speed.rs` does that.
#[derive(Debug, Clone)]
pub struct SweepLog {
    pub heightmap: Heightmap,
    pub tri_dexel: TriDexel,
    pub moves: Vec<SweepMove>,
}

impl TriRun {
    fn mismatch(&mut self, what: String) {
        if self.agree.first_mismatch.is_none() {
            self.agree.first_mismatch = Some(what);
        }
    }

    fn feed(&mut self, cutter: &CutterShape, s: &PoseSegment, grow: f64, c: &FeedContact) {
        if let Some(log) = &mut self.log {
            log.push(SweepMove::Feed {
                cutter: *cutter,
                seg: *s,
                grow,
            });
        }
        if self.agree.error.is_some() {
            return;
        }
        self.agree.feeds += 1;
        self.agree.heightmap_mm3 += c.contact.removed_volume;
        match self.model.cut(cutter, s, grow) {
            Ok(t) => {
                if t != *c {
                    self.agree.feed_mismatches += 1;
                    self.mismatch(format!(
                        "feed {} -> {}: heightmap {c:?}, tri-dexel {t:?}",
                        s.from.p, s.to.p
                    ));
                }
            }
            Err(u) => self.agree.error = Some(u.message),
        }
    }

    fn rapid(
        &mut self,
        cutter: &CutterShape,
        s: &PoseSegment,
        sweep: RapidSweep,
        noise: f64,
        r: &RapidContact,
    ) {
        if let Some(log) = &mut self.log {
            log.push(SweepMove::Rapid {
                cutter: *cutter,
                seg: *s,
                sweep,
                noise,
            });
        }
        if self.agree.error.is_some() {
            return;
        }
        self.agree.rapids += 1;
        match self.model.rapid_contact(cutter, s, sweep, noise) {
            Ok(t) => {
                if t != *r {
                    self.agree.rapid_mismatches += 1;
                    self.mismatch(format!(
                        "rapid {} -> {}: heightmap {r:?}, tri-dexel {t:?}",
                        s.from.p, s.to.p
                    ));
                }
            }
            Err(u) => self.agree.error = Some(u.message),
        }
    }

    /// The final comparison: Z tops against the heightmap's cells, and the three directions at
    /// every lattice point inside the stock box (a point within 1e-4 mm of an end of each
    /// disagreeing ray is rounding: f32 ends, the searches' 1e-7 mm).
    fn finish(mut self, hm: &Heightmap, stock: &StockShape) -> StockAgreement {
        let t = &self.model;
        let g = t.grid;
        self.agree.cell = g.cell;
        self.agree.rays = t.rays() as u64;
        self.agree.x_mm3 = t.side.x_mm3;
        self.agree.y_mm3 = t.side.y_mm3;
        if self.agree.error.is_some() {
            return self.agree;
        }
        for j in 0..g.ny {
            for i in 0..g.nx {
                let h = hm
                    .cell(i, j)
                    .map(|c| c.0)
                    .filter(|h| f64::from(*h) > hm.bottom());
                if t.z_top(i, j) != h {
                    self.agree.top_mismatches += 1;
                }
            }
        }
        let StockShape::Box { min, max } = *stock else {
            return self.agree;
        };
        let holds = |iv: &[[f32; 2]], q: f64| {
            iv.iter()
                .any(|&[a, b]| f64::from(a) <= q && q <= f64::from(b))
        };
        let gap = |iv: &[[f32; 2]], q: f64| {
            iv.iter()
                .flat_map(|&[a, b]| [a, b])
                .map(|e| (f64::from(e) - q).abs())
                .fold(f64::INFINITY, f64::min)
        };
        for j in 0..g.ny {
            let y = g.cy(j);
            if !(min.y..=max.y).contains(&y) {
                continue;
            }
            let xs: Vec<Vec<[f32; 2]>> = (0..t.zl.nz).map(|k| t.x_ray(j, k)).collect();
            for i in 0..g.nx {
                let x = g.cx(i);
                if !(min.x..=max.x).contains(&x) {
                    continue;
                }
                let zr = t.z_ray(i, j);
                for (k, xr) in xs.iter().enumerate() {
                    let z = t.cz(k);
                    if !(min.z..=max.z).contains(&z) {
                        continue;
                    }
                    let yr = t.y_ray(i, k);
                    self.agree.lattice_points += 1;
                    let (a, b, c) = (holds(xr, x), holds(&yr, y), holds(&zr, z));
                    if a == b && b == c {
                        continue;
                    }
                    self.agree.lattice_disagree += 1;
                    // The distance to the nearest end among the rays on the minority side.
                    let mut d = f64::INFINITY;
                    let maj = (a as u8 + b as u8 + c as u8) >= 2;
                    if a != maj {
                        d = d.min(gap(xr, x));
                    }
                    if b != maj {
                        d = d.min(gap(&yr, y));
                    }
                    if c != maj {
                        d = d.min(gap(&zr, z));
                    }
                    self.agree.lattice_worst_mm = self.agree.lattice_worst_mm.max(d);
                }
            }
        }
        self.agree
    }
}

/// Runs a verification with the tri-dexel stock beside the heightmap (oracle.md §3, M5.47):
/// every feed move and rapid goes to both, and their observations are compared move by move;
/// at the end the Z tops, the three directions at every lattice point and the volumes. The
/// tri-dexel takes the heightmap's cell, at most `tridexel_rays_max` rays and
/// `dexel_intervals_max` intervals a ray. `None` when the run has no heightmap.
pub fn stock_agreement(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<(Report, Option<StockAgreement>), Cancelled> {
    agreement_run(files, input, cancel, false).map(|(r, a, _)| (r, a))
}

/// [`stock_agreement`]'s run, recording every stock-model call (M6.20): the models before the
/// run and the calls, `None` when the run has no heightmap or the tri-dexel stock could not be
/// built for it.
pub fn sweep_log(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<Option<SweepLog>, Cancelled> {
    agreement_run(files, input, cancel, true).map(|(_, _, l)| l)
}

type AgreementRun = (Report, Option<StockAgreement>, Option<SweepLog>);

fn agreement_run(
    files: &[ProgramFile],
    input: &VerifyInput,
    cancel: &Cancel,
    log: bool,
) -> Result<AgreementRun, Cancelled> {
    cancel.check()?;
    let mut col = Collector::default();
    let tol = match Tolerances::owner() {
        Ok(t) => t,
        Err(e) => {
            col.push(Finding::new(code::INVALID_INPUT, Severity::Block, e));
            return Ok((finish(col, Vec::new(), empty_metrics(0.0)), None, None));
        }
    };
    let mut run = Run::new(InputRef::Borrowed(input), &tol, &mut col, true, cancel);
    let mut start = None;
    if let Some(hm) = &run.hm {
        let margin = run
            .tools
            .values()
            .map(|t| t.shape.radius().max(t.shape.shank_radius()))
            .fold(0.0f64, f64::max);
        let res = Resolution { cell: hm.grid.cell };
        let mut agree = StockAgreement::default();
        match TriDexel::from_stock_capped(
            &input.stock,
            &res,
            margin,
            tol.tridexel_rays_max,
            &[],
            tol.dexel_intervals_max,
        ) {
            Ok(model) => {
                if model.grid != hm.grid {
                    agree.error = Some("the tri-dexel grid differs from the heightmap's".into());
                }
                if log {
                    start = Some((hm.clone(), model.clone()));
                }
                run.tri = Some(TriRun {
                    model,
                    agree,
                    log: log.then(Vec::new),
                });
            }
            Err(u) => {
                agree.error = Some(u.message);
                let report = finish(col, Vec::new(), empty_metrics(0.0));
                return Ok((report, Some(agree), None));
            }
        }
    }
    run.go()?;
    let mut file_reports = Vec::new();
    for (fi, file) in files.iter().enumerate() {
        let (removed, moves) = run.file(fi, file, &mut col);
        run.go()?;
        file_reports.push((file.name.clone(), removed, moves));
    }
    let mut sweeps = None;
    let agree = match (run.tri.take(), &run.hm) {
        (Some(mut t), Some(hm)) => {
            if let (Some(moves), Some((heightmap, tri_dexel))) = (t.log.take(), start) {
                sweeps = Some(SweepLog {
                    heightmap,
                    tri_dexel,
                    moves,
                });
            }
            Some(t.finish(hm, &input.stock))
        }
        _ => None,
    };
    let metrics = run.compare(&mut col, achievable::PROFILE_WORK_CAP)?;
    Ok((finish(col, file_reports, metrics), agree, sweeps))
}

/// Verifies a laser program (oracle.md §2b): the files in order, read in laser mode, with the
/// static checks of every program and the laser's checks in place of a cutter's simulation;
/// then the burnt track against the drawing. `input`'s tools, spindle range and the stock's
/// material are not used; its part is what the head must not enter.
pub fn verify_laser(files: &[ProgramFile], input: &VerifyInput, laser: &LaserInput) -> Report {
    match verify_laser_cancellable(files, input, laser, &Cancel::never()) {
        Ok(r) => r,
        Err(Cancelled) => {
            let mut col = Collector::default();
            col.push(Finding::new(
                code::CANCELLED,
                Severity::Block,
                "the verification stopped before its end",
            ));
            finish(col, Vec::new(), empty_metrics(0.0))
        }
    }
}

/// [`verify_laser`] that checks `cancel` between moves and within the track judgement; once
/// the token is set it returns `Err(Cancelled)` and never a report.
pub fn verify_laser_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    cancel: &Cancel,
) -> Result<Report, Cancelled> {
    verify_laser_focus_cancellable(files, input, laser, &FocusInput::default(), cancel)
}

/// [`verify_laser`] with the drawing's lines projected onto parts (oracle.md §2b item 7,
/// D159): the focus of every burning move near one is judged against that part's surface.
pub fn verify_laser_focus(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    focus: &FocusInput,
) -> Report {
    match verify_laser_focus_cancellable(files, input, laser, focus, &Cancel::never()) {
        Ok(r) => r,
        Err(Cancelled) => {
            let mut col = Collector::default();
            col.push(Finding::new(
                code::CANCELLED,
                Severity::Block,
                "the verification stopped before its end",
            ));
            finish(col, Vec::new(), empty_metrics(0.0))
        }
    }
}

/// [`verify_laser_focus`] that checks `cancel` as [`verify_laser_cancellable`] does.
pub fn verify_laser_focus_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    focus: &FocusInput,
    cancel: &Cancel,
) -> Result<Report, Cancelled> {
    verify_laser_run(files, input, laser, focus, None, cancel)
}

/// [`verify_laser`] of a drawing wrapped onto a cylinder (M7.22; oracle.md §2b item 6):
/// `laser`'s lines and fills lie in the unrolled plane of `wrap` (`x` along the axis, `y` the
/// arc length at the wrap radius, M7.7's map), and the burnt track is judged there. The wrap's
/// axis must be the line of the setup's one part-side rotary joint and the setup a rotary one
/// (the clearance cylinder), else `invalid_input`. No line is projected onto a part (D159's
/// focus check reads the WCS, not the unrolled plane).
pub fn verify_laser_wrapped(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    wrap: &crate::laser_rotary::Wrap,
) -> Report {
    match verify_laser_wrapped_cancellable(files, input, laser, wrap, &Cancel::never()) {
        Ok(r) => r,
        Err(Cancelled) => {
            let mut col = Collector::default();
            col.push(Finding::new(
                code::CANCELLED,
                Severity::Block,
                "the verification stopped before its end",
            ));
            finish(col, Vec::new(), empty_metrics(0.0))
        }
    }
}

/// [`verify_laser_wrapped`] that checks `cancel` as [`verify_laser_cancellable`] does.
pub fn verify_laser_wrapped_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    wrap: &crate::laser_rotary::Wrap,
    cancel: &Cancel,
) -> Result<Report, Cancelled> {
    verify_laser_run(
        files,
        input,
        laser,
        &FocusInput::default(),
        Some(wrap),
        cancel,
    )
}

/// Whether `wrap` lies on the line of `input`'s one part-side rotary joint, on a rotary setup:
/// `Err` says why not. An identity check of two copies of one line, so rounding alone.
fn wrap_fits(input: &VerifyInput, wrap: &crate::laser_rotary::Wrap) -> Result<(), String> {
    let w = wrap;
    if !(w.origin.is_finite() && w.axis.is_finite() && w.radius.is_finite() && w.radius > 0.0) {
        return Err("the wrap needs a finite origin and axis and a radius above 0".to_owned());
    }
    use crate::rotary::PERPENDICULAR;
    use crate::rotary::SAME_LINE;
    if (w.axis.length() - 1.0).abs() > SAME_LINE || w.axis.z.abs() > PERPENDICULAR {
        return Err("the wrap's axis must be a unit vector normal to Z".to_owned());
    }
    if !matches!(input.expect.clearance, Clearance::Cylinder { .. }) {
        return Err("a wrapped drawing needs a rotary setup (the clearance cylinder)".to_owned());
    }
    let chain = &input.kinematics;
    let Some(pathcraft_kin::Joint {
        dir,
        kind: pathcraft_kin::JointKind::Rotary { pivot, .. },
        ..
    }) = chain
        .single_part_rotary()
        .and_then(|i| chain.joints().get(i))
    else {
        return Err("a wrapped drawing needs one part-side rotary joint".to_owned());
    };
    let k = dir.get();
    let off = w.origin - *pivot;
    let across = off - k * off.dot(k);
    if k.cross(w.axis).length() > SAME_LINE || across.length() > SAME_LINE * (1.0 + pivot.length())
    {
        return Err("the wrap's axis is not the line of the rotary joint".to_owned());
    }
    Ok(())
}

fn verify_laser_run(
    files: &[ProgramFile],
    input: &VerifyInput,
    laser: &LaserInput,
    focus: &FocusInput,
    wrap: Option<&crate::laser_rotary::Wrap>,
    cancel: &Cancel,
) -> Result<Report, Cancelled> {
    cancel.check()?;
    let mut col = Collector::default();
    let tol = match Tolerances::owner() {
        Ok(t) => t,
        Err(e) => {
            col.push(Finding::new(code::INVALID_INPUT, Severity::Block, e));
            return Ok(finish(col, Vec::new(), empty_metrics(0.0)));
        }
    };
    let mut run = Run::new_with(
        InputRef::Borrowed(input),
        &tol,
        &mut col,
        true,
        cancel,
        Some(laser.clone()),
    );
    if let Some(w) = wrap {
        match wrap_fits(input, w) {
            Ok(()) => {
                if let Some(lz) = &mut run.laser {
                    lz.wrap = Some(*w);
                }
            }
            Err(m) => {
                col.push(Finding::new(code::INVALID_INPUT, Severity::Block, m));
                run.inputs_ok = false;
            }
        }
    }
    run.go()?;
    let mut file_reports = Vec::new();
    for (fi, file) in files.iter().enumerate() {
        let (removed, moves) = run.file(fi, file, &mut col);
        run.go()?;
        file_reports.push((file.name.clone(), removed, moves));
    }
    run.envelope_spans(&mut col);
    let mut metrics = run.compare(&mut col, 0)?;
    let eps = tol.arc_chord_cell_fraction * input.resolution.cell;
    // A wrapped drawing's points are in its unrolled plane: findings give them in the WCS.
    let wrapped = run.laser.as_ref().and_then(|l| l.wrap);
    let to_wcs = |p: Vec3| match wrapped {
        Some(w) => w.roll(p),
        None => p,
    };
    if let Some(lz) = &run.laser
        && run.inputs_ok
    {
        let period = wrapped.map(|w| w.period());
        match crate::laser::judge_track(&lz.pieces, &lz.input, tol.laser_track_mm, period, cancel) {
            Ok(t) => {
                // Between samples a stray passes unseen by at most half the spacing, on an arc
                // plus the chord error.
                metrics.sweep_error_mm = t.sampling_mm + if run.had_arcs { eps } else { 0.0 };
                metrics.laser_coverage_pct = Some(t.coverage_pct);
                metrics.laser_off_track_mm = Some(t.off_track);
                for (&(fi, line), &(d, p, column, exact)) in &t.outside {
                    let how = if exact {
                        format!("{d} mm")
                    } else {
                        format!("more than {d} mm")
                    };
                    col.push(
                        Finding::new(
                            code::BURN_OUTSIDE,
                            Severity::Block,
                            format!("the beam burns {how} from the drawing"),
                        )
                        .at_line(fi, line, column)
                        .point(to_wcs(p).x, to_wcs(p).y, to_wcs(p).z)
                        .value(d)
                        .limit(tol.laser_track_mm),
                    );
                }
                if t.unburnt_length > 0.0 || t.unburnt_area > 0.0 {
                    let q2 = t.unburnt_at.unwrap_or_default();
                    let q = match wrapped {
                        Some(w) => w.roll(Vec3::new(q2.x, q2.y, w.radius)),
                        None => Vec3::new(q2.x, q2.y, 0.0),
                    };
                    col.push(
                        Finding::new(
                            code::UNBURNT,
                            Severity::Warn,
                            format!(
                                "the beam leaves {} mm of drawn lines and {} mm² of filled regions unburnt",
                                t.unburnt_length, t.unburnt_area
                            ),
                        )
                        .point(q.x, q.y, q.z)
                        .value(100.0 - t.coverage_pct),
                    );
                }
            }
            Err(Ok(m)) => col.push(Finding::new(code::UNSUPPORTED, Severity::Block, m)),
            Err(Err(Cancelled)) => return Err(Cancelled),
        }
        laser_focus(
            &lz.pieces,
            &lz.input,
            focus,
            tol.laser_track_mm,
            cancel,
            &mut col,
            &mut metrics,
        )?;
    }
    let mut report = finish(col, file_reports, metrics);
    report.motion = std::mem::take(&mut run.motion);
    Ok(report)
}

/// The focus of a laser program's projected lines (oracle.md §2b item 7, D159): bad focus
/// data is `invalid_input`, a focus past its tolerance `focus_off_surface`.
fn laser_focus(
    pieces: &[BurnPiece],
    laser: &LaserInput,
    focus: &FocusInput,
    track: f64,
    cancel: &Cancel,
    col: &mut Collector,
    metrics: &mut Metrics,
) -> Result<(), Cancelled> {
    if let Err(m) = focus.check(laser) {
        col.push(Finding::new(
            code::INVALID_INPUT,
            Severity::Block,
            format!("laser focus: {m}"),
        ));
        return Ok(());
    }
    let r = match crate::focus::judge_focus(pieces, laser, focus, track, cancel) {
        Ok(r) => r,
        Err(Ok(m)) => {
            col.push(Finding::new(code::UNSUPPORTED, Severity::Block, m));
            return Ok(());
        }
        Err(Err(c)) => return Err(c),
    };
    metrics.laser_focus_off_mm = r.worst_mm;
    for (&(fi, line), off) in &r.off {
        let p = off.at;
        let f = match off.height {
            Some(h) => Finding::new(
                code::FOCUS_OFF_SURFACE,
                Severity::Block,
                format!(
                    "the focus lies {} mm {} the surface of `{}` (focus tolerance {} mm)",
                    h.abs(),
                    if h > 0.0 { "above" } else { "below" },
                    off.surface,
                    off.tolerance
                ),
            )
            .value(h.abs()),
            None => Finding::new(
                code::FOCUS_OFF_SURFACE,
                Severity::Block,
                format!(
                    "the beam burns a line projected onto `{}` where no surface of it lies under the focus",
                    off.surface
                ),
            ),
        };
        col.push(
            f.at_line(fi, line, off.column)
                .point(p.x, p.y, p.z)
                .limit(off.tolerance),
        );
    }
    Ok(())
}

/// A point of a sequence: after the first `line` lines of file `file` (0: before its first
/// line; past its last line: the whole file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SnapshotAt {
    pub file: usize,
    pub line: usize,
}

/// The most cells one [`stock_snapshots`] call returns over all its snapshots (snapshots × grid
/// cells; 8 bytes each). Past it the call is an error, never a shorter result.
pub const MAX_SNAPSHOT_CELLS: u64 = 64_000_000;

/// The first `lines` lines of `text` with their terminators (`\n`, `\r` or `\r\n`); all of it
/// when it has fewer.
pub fn first_lines(text: &[u8], lines: usize) -> &[u8] {
    let mut pos = 0usize;
    for _ in 0..lines {
        let Some(rest) = text.get(pos..).filter(|r| !r.is_empty()) else {
            break;
        };
        let end = rest
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(rest.len());
        let mut next = end.saturating_add(1);
        if rest.get(end) == Some(&b'\r') && rest.get(next) == Some(&b'\n') {
            next = next.saturating_add(1);
        }
        pos = pos.saturating_add(next).min(text.len());
    }
    text.get(..pos).unwrap_or(text)
}

/// The cut-off sequence a snapshot stands for: the files before `at.file` whole, then `at.file`
/// cut after its first `at.line` lines ([`first_lines`]).
pub fn prefix_files(files: &[ProgramFile], at: SnapshotAt) -> Vec<ProgramFile> {
    let mut out: Vec<ProgramFile> = files.iter().take(at.file).cloned().collect();
    if let Some(f) = files.get(at.file) {
        out.push(ProgramFile {
            name: f.name.clone(),
            text: first_lines(&f.text, at.line).to_vec(),
            tool: f.tool,
        });
    }
    out
}

/// The stock after each point of `at`, in one pass over the sequence (simulation playback).
/// Each result is exactly the stock [`verify_sequence_with_stock`] returns for
/// [`prefix_files`]`(files, at[i])`, cell for cell and bit for bit (`None` where it returns
/// none). The pass runs only what changes the stock: no report, no comparison with the part, no
/// rapid, fixture or exact part checks (none of them changes the stock), and it stops after the
/// last point.
///
/// The oracle reads each file whole, so a point's events come from the whole file's reading
/// only where reading the cut-off text gives the same events up to that line; elsewhere (a
/// reading error, an unclosed `%`) the point is computed from the cut-off sequence itself. Points
/// in a file that does not read, and whose cut-off text does not read either, get the stock from
/// before that file, as the cut-off sequence does.
///
/// Errors: a point names no file, or the snapshots need more than [`MAX_SNAPSHOT_CELLS`] cells.
pub fn stock_snapshots(
    files: &[ProgramFile],
    input: &VerifyInput,
    at: &[SnapshotAt],
) -> Result<Vec<Option<Heightmap>>, Unsupported> {
    stock_snapshots_cancellable(files, input, at, &Cancel::never())
}

/// [`stock_snapshots`] that checks `cancel` between the moves it runs and within long ones. Once
/// the token is set it returns the error [`code::CANCELLED`] at its next checkpoint, never a
/// stock; uncancelled, it returns exactly what [`stock_snapshots`] returns.
pub fn stock_snapshots_cancellable(
    files: &[ProgramFile],
    input: &VerifyInput,
    at: &[SnapshotAt],
    cancel: &Cancel,
) -> Result<Vec<Option<Heightmap>>, Unsupported> {
    Ok(snapshot_pass(
        files,
        input,
        at,
        cancel,
        SnapMode::Heightmap,
        &mut RegionBudget::new(),
    )?
    .into_iter()
    .map(|s| s.hm.map(|b| *b))
    .collect())
}

/// The thread region's stock after each point of `at` (simulation playback, M5.48): each
/// exactly the region's stock ([`RegionStock`]) of a full run of [`prefix_files`]`(files,
/// at[i])`, column for column and bit for bit, from the same pass as [`stock_snapshots`] and
/// with its rules for a point whose cut-off text reads differently. `None` where that run has
/// no region (no thread mill cut, or no stock model). Outside the region the stock is
/// [`stock_snapshots`]' heightmap.
///
/// A snapshot holds the region's Z columns only, not a full 3-D stock: the region's X and Y
/// rays judge it (oracle.md §2c item 2) but are not part of a snapshot.
///
/// Errors: a point names no file, or the snapshots (a column and each of its intervals an
/// entry), or the tiles kept to make them, would hold more than [`MAX_SNAPSHOT_CELLS`] entries.
pub fn region_snapshots(
    files: &[ProgramFile],
    input: &VerifyInput,
    at: &[SnapshotAt],
    cancel: &Cancel,
) -> Result<Vec<Option<RegionStock>>, Unsupported> {
    Ok(snapshot_pass(
        files,
        input,
        at,
        cancel,
        SnapMode::Region,
        &mut RegionBudget::new(),
    )?
    .into_iter()
    .map(|s| s.region.map(|b| *b))
    .collect())
}

/// The tri-dexel stock of a rotary setup after each point of `at` (simulation playback,
/// M6.10): each exactly the [`TriDexel`] of a full run of [`prefix_files`]`(files, at[i])`,
/// every ray's intervals bit for bit, from the same pass as [`stock_snapshots`] and with its
/// rules for a point whose cut-off text reads differently. A rotary setup (a cylinder
/// clearance, D68) is judged on this stock, cylinder stock and any fixed tool axis included,
/// so a snapshot is the full 3-D stock: Z, X and Y rays.
///
/// `None` on a table setup, where the tri-dexel is not the judged stock (the heightmap is,
/// with M5.48's thread region): a caller draws [`stock_snapshots`] and [`region_snapshots`]
/// there. On a rotary setup those two give `None`.
///
/// Errors: a point names no file, or the snapshots hold more than [`MAX_SNAPSHOT_CELLS`]
/// rays and further intervals together.
pub fn tri_dexel_snapshots(
    files: &[ProgramFile],
    input: &VerifyInput,
    at: &[SnapshotAt],
    cancel: &Cancel,
) -> Result<Vec<Option<TriDexel>>, Unsupported> {
    Ok(snapshot_pass(
        files,
        input,
        at,
        cancel,
        SnapMode::TriDexel,
        &mut RegionBudget::new(),
    )?
    .into_iter()
    .map(|s| s.tdx.map(|b| *b))
    .collect())
}

/// Which stock a [`snapshot_pass`] keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SnapMode {
    Heightmap,
    Region,
    TriDexel,
}

/// One snapshot of [`snapshot_pass`]: the stock its mode keeps.
#[derive(Debug, Clone, Default)]
struct Snap {
    // Boxed: the pass sizes one per point before any cap is checked, so an empty one stays
    // three pointers (review of #609's fixes, O1).
    hm: Option<Box<Heightmap>>,
    region: Option<Box<RegionStock>>,
    tdx: Option<Box<TriDexel>>,
}

/// The pass of [`stock_snapshots`] and [`region_snapshots`]; the region's snapshots of the
/// whole call, its fallback points included, share `budget`.
fn snapshot_pass(
    files: &[ProgramFile],
    input: &VerifyInput,
    at: &[SnapshotAt],
    cancel: &Cancel,
    mode: SnapMode,
    budget: &mut RegionBudget,
) -> Result<Vec<Snap>, Unsupported> {
    cancel.check().map_err(cancelled)?;
    let bad = |m: String| Unsupported {
        code: code::INVALID_INPUT,
        message: m,
    };
    if let Some(a) = at.iter().find(|a| a.file >= files.len()) {
        return Err(bad(format!(
            "snapshot point names file {}, but the sequence has {} file(s)",
            a.file,
            files.len()
        )));
    }
    let mut out: Vec<Snap> = vec![Snap::default(); at.len()];
    let Ok(tol) = Tolerances::owner() else {
        return Ok(out); // as verify_sequence_with_stock: no stock model
    };
    let mut col = Collector::default();
    let mut run = Run::new(InputRef::Borrowed(input), &tol, &mut col, false, cancel);
    // The judged stock: the tri-dexel on a rotary setup, the heightmap (and its thread
    // region) elsewhere. A mode whose stock is not the judged one has nothing to return.
    let rotary = run.rotary.is_some();
    match mode {
        SnapMode::TriDexel if !rotary => return Ok(out),
        SnapMode::Heightmap | SnapMode::Region if rotary || run.hm.is_none() => return Ok(out),
        _ => {}
    }
    if mode == SnapMode::Heightmap {
        let cells = run.hm.as_ref().map_or(0, |h| h.grid.cells() as u64);
        if cells.saturating_mul(at.len() as u64) > MAX_SNAPSHOT_CELLS {
            return Err(bad(format!(
                "{} snapshots of {cells} cells each are more than {MAX_SNAPSHOT_CELLS} cells",
                at.len()
            )));
        }
    }
    if mode == SnapMode::TriDexel {
        // Every snapshot holds at least the stock's rays, and they never change: refuse before
        // the pass what cannot fit (review of #609, B3). Growth during the pass is counted per
        // snapshot (`grab`).
        let rays = run.tri_dexel().map_or(0, |t| t.rays() as u64);
        if rays.saturating_mul(at.len() as u64) > MAX_SNAPSHOT_CELLS {
            return Err(bad(format!(
                "{} snapshots of {rays} rays each are more than {MAX_SNAPSHOT_CELLS} rays and \
                 intervals",
                at.len()
            )));
        }
    }
    let mut order: Vec<(SnapshotAt, usize)> = at.iter().copied().zip(0..).collect();
    order.sort();
    let mut fallback: Vec<usize> = Vec::new();
    // Tri-dexel rays and intervals over all snapshots of the call (a region's count against
    // `budget`).
    let mut intervals = 0u64;
    let mut next = 0usize;
    for (fi, file) in files.iter().enumerate() {
        if next >= order.len() {
            break;
        }
        let start = next;
        while order.get(next).is_some_and(|(a, _)| a.file == fi) {
            next += 1;
        }
        let here = order.get(start..next).unwrap_or(&[]);
        let full = run.read(&file.text);
        // (events of this file before the snapshot, result index)
        let mut direct: Vec<(usize, usize)> = Vec::new();
        for &(a, i) in here {
            match (&full, run.read(first_lines(&file.text, a.line))) {
                (Err(_), Err(_)) => direct.push((0, i)),
                (Ok(p), Ok(q)) => {
                    let k = p.events.iter().take_while(|e| e.line <= a.line).count();
                    if p.events.get(..k) == Some(q.events.as_slice()) {
                        direct.push((k, i));
                    } else {
                        fallback.push(i);
                    }
                }
                _ => fallback.push(i),
            }
        }
        direct.sort();
        let events: &[gcode::Event] = match &full {
            Ok(p) => &p.events,
            Err(_) => &[],
        };
        let last = next >= order.len();
        let mut st = run.begin_file(fi, file, &mut col);
        // As the checking run, so a move that first sets an angle is a rotation here too
        // (review of #609, B2).
        st.rotary_set = full.as_ref().map_or([None; 3], |p| p.rotary_set);
        let mut d = 0usize;
        for (k, ev) in events.iter().enumerate() {
            while let Some(&(_, i)) = direct.get(d).filter(|(dk, _)| *dk == k) {
                grab(
                    &mut run,
                    &mut out,
                    i,
                    (mode, cancel),
                    (&mut intervals, budget),
                )?;
                d += 1;
            }
            if last && d >= direct.len() {
                break;
            }
            run.event(&mut st, ev, &mut col);
            run.go().map_err(cancelled)?;
        }
        for &(_, i) in direct.get(d..).unwrap_or(&[]) {
            grab(
                &mut run,
                &mut out,
                i,
                (mode, cancel),
                (&mut intervals, budget),
            )?;
        }
    }
    // Points whose cut-off text reads differently: the cut-off sequence itself, read whole
    // (its last file is then its own full text, so this does not recurse further).
    for i in fallback {
        let Some(&a) = at.get(i) else { continue };
        let end = SnapshotAt {
            file: a.file,
            line: usize::MAX,
        };
        let stock = snapshot_pass(&prefix_files(files, a), input, &[end], cancel, mode, budget)?;
        let snap = stock.into_iter().next().unwrap_or_default();
        add_intervals(&mut intervals, tdx_size(snap.tdx.as_deref()))?;
        if let Some(o) = out.get_mut(i) {
            *o = snap;
        }
    }
    Ok(out)
}

/// The size of a tri-dexel snapshot: its rays and their further intervals.
fn tdx_size(t: Option<&TriDexel>) -> u64 {
    t.map_or(0, TriDexel::intervals)
}

/// Counts `n` more tri-dexel rays and intervals against [`MAX_SNAPSHOT_CELLS`] (a region
/// snapshot counts against its [`RegionBudget`] instead).
fn add_intervals(total: &mut u64, n: u64) -> Result<(), Unsupported> {
    *total = total.saturating_add(n);
    if *total > MAX_SNAPSHOT_CELLS {
        return Err(Unsupported {
            code: code::INVALID_INPUT,
            message: format!(
                "the snapshots hold more than {MAX_SNAPSHOT_CELLS} rays and intervals"
            ),
        });
    }
    Ok(())
}

/// Takes the snapshot `i` of the pass from the run as it stands.
fn grab(
    run: &mut Run<'_>,
    out: &mut [Snap],
    i: usize,
    (mode, cancel): (SnapMode, &Cancel),
    (intervals, budget): (&mut u64, &mut RegionBudget),
) -> Result<(), Unsupported> {
    // Each pass keeps only its mode's stock. A tri-dexel snapshot is counted before it is
    // cloned, a region snapshot by its budget as it is built.
    let snap = match mode {
        SnapMode::Heightmap => Snap {
            hm: run.hm.clone().map(Box::new),
            ..Snap::default()
        },
        SnapMode::Region => Snap {
            region: run
                .region_stock(cancel, budget)
                .map_err(region_stop)?
                .map(Box::new),
            ..Snap::default()
        },
        SnapMode::TriDexel => {
            add_intervals(intervals, tdx_size(run.tri_dexel()))?;
            Snap {
                tdx: run.tri_dexel().cloned().map(Box::new),
                ..Snap::default()
            }
        }
    };
    if let Some(o) = out.get_mut(i) {
        *o = snap;
    }
    Ok(())
}

/// The error a region snapshot or playback call returns when it stops without a stock.
pub(crate) fn region_stop(s: RegionStop) -> Unsupported {
    match s {
        RegionStop::Cancelled(c) => cancelled(c),
        RegionStop::TooLarge(m) => Unsupported {
            code: code::INVALID_INPUT,
            message: m,
        },
    }
}

/// The error a cancelled snapshot or playback call returns.
pub(crate) fn cancelled(_: Cancelled) -> Unsupported {
    Unsupported {
        code: code::CANCELLED,
        message: "cancelled".to_owned(),
    }
}

fn finish(col: Collector, per_file: Vec<(String, f64, u64)>, metrics: Metrics) -> Report {
    let files: Vec<FileReport> = per_file
        .into_iter()
        .enumerate()
        .map(|(i, (name, removed, moves))| FileReport {
            name,
            pass: !col.file_blocked(i),
            counts: col.file_counts(i),
            removed_volume_mm3: removed,
            moves,
        })
        .collect();
    let (pass, findings, counts) = col.finish();
    let blind_spot = if metrics.tri_dexel {
        crate::report::BLIND_SPOT_TRI_DEXEL
    } else {
        BLIND_SPOT
    };
    Report {
        pass,
        findings,
        counts,
        files,
        metrics,
        engagement: None,
        motion: Vec::new(),
        blind_spot,
    }
}

fn empty_metrics(cell: f64) -> Metrics {
    Metrics {
        coverage_pct: 0.0,
        coverage_by_face: Vec::new(),
        tri_dexel: false,
        removed_volume_mm3: 0.0,
        max_gouge_mm: 0.0,
        max_leftover_mm: 0.0,
        cell_mm: cell,
        cell_coarsened: false,
        grid_cells: 0,
        sweep_error_mm: 0.0,
        fk_subdivision_mm: 0.0,
        tol_gouge_mm: 0.0,
        tol_leftover_mm: 0.0,
        tessellation_tol_mm: None,
        ignored_leftover_area_mm2: 0.0,
        unselected_leftover_area_mm2: 0.0,
        unselected_leftover_max_mm: 0.0,
        scrap_area_mm2: 0.0,
        achievable_surface: false,
        achievable_skipped_cells: 0,
        scallop_mm: None,
        fine_cell_mm: None,
        fine_cells: 0,
        laser_coverage_pct: None,
        laser_off_track_mm: None,
        laser_focus_off_mm: None,
        part_closed: false,
        runtime_ms: None,
    }
}

fn fin(x: f64) -> bool {
    x.is_finite()
}

/// The input a [`Run`] reads: borrowed for one verification, shared for a [`crate::StockPlayer`]
/// that outlives the call that made it.
#[derive(Clone)]
pub(crate) enum InputRef<'a> {
    Borrowed(&'a VerifyInput),
    Shared(Arc<VerifyInput>),
}

impl std::ops::Deref for InputRef<'_> {
    type Target = VerifyInput;
    fn deref(&self) -> &VerifyInput {
        match self {
            InputRef::Borrowed(i) => i,
            InputRef::Shared(i) => i,
        }
    }
}

/// State shared by the files of one sequence.
#[derive(Clone)]
pub(crate) struct Run<'a> {
    input: InputRef<'a>,
    tol: Tolerances,
    tools: BTreeMap<u32, ToolModel>,
    hm: Option<Heightmap>,
    /// The tri-dexel stock beside the heightmap, for [`stock_agreement`] only.
    tri: Option<TriRun>,
    /// A rotary setup's stock and turned solids (M6.8, D68): set under the clearance cylinder,
    /// where the heightmap is not built.
    rotary: Option<RotaryRun>,
    /// A table setup's holder stacks (M6.21), with checks only.
    table_holder: Option<TableHolder>,
    /// The joint values of the move being run (M6.8: the machine's axes for its rapids).
    move_joints: Option<(Joints, Joints)>,
    exact: Option<ExactPart>,
    part_closed: bool,
    /// (file, line, column) of every feed move, by blame tag − 1 (with `checks` only).
    moves: Vec<(usize, usize, usize)>,
    /// Feed moves tagged so far (the next blame tag is one more).
    tagged: usize,
    /// Joint value span per axis letter (span envelope check without `wcs_origin`).
    spans: BTreeMap<char, (f64, f64, usize, usize, usize)>,
    /// XY box of stock ∪ part: rapids over it must stay on the clearance surface.
    work: (f64, f64, f64, f64),
    /// Axes moved without limits (reported once each).
    missing_axes: BTreeSet<char>,
    inputs_ok: bool,
    clearance_z: Option<f64>,
    /// The keep-down rapid policy's clearance (M2h.15); `None`: rapids retract.
    keep_down: Option<f64>,
    /// The clearance cylinder of a rotary setup (M6.6), checked against the chain and the
    /// stock; `None` under a plane.
    cylinder: Option<Cylinder>,
    /// Whether the move being run turns a rotary joint (M6.6), for its rapid's pieces, and the
    /// move's end poses then: D64 judges such a rapid at its lower end.
    rotating: bool,
    move_ends: Option<(Pose, Pose)>,
    /// The largest joint-space subdivision bound used (mm; the report's `fk_subdivision_mm`).
    fk_bound: f64,
    /// The timing and pose path of every feed move that turns a rotary joint or runs in G93
    /// (M7.6), with checks only: the report's `motion`.
    motion: Vec<crate::report::MoveRecord>,
    /// Fixtures in the WCS.
    obstacles: Vec<Obstacle>,
    /// Tools the program loads: the achievable surface is theirs.
    used_tools: BTreeSet<u32>,
    /// Whether an arc was simulated (its chord tolerance is then an error bound).
    had_arcs: bool,
    /// False for a snapshot run: only what changes the stock runs.
    checks: bool,
    /// The smallest rectangle holding every cell the feed moves lowered since it was last taken.
    pub(crate) changed: Option<CellRect>,
    /// The caller's cancellation token, checked at the run's checkpoints ([`Run::stop`]).
    cancel: Cancel,
    /// A checkpoint found the token set: the run does no more work, and its results are void.
    stopped: bool,
    /// The engagement measurement, when the caller asked for it.
    meter: Option<Meter>,
    /// The feed-move log for the engraving region's fine cells, when a tool is a cone cutter
    /// (oracle.md §3; [`crate::fine`]).
    fine: Option<FineLog>,
    /// The thread region's log, when a tool is a thread mill (oracle.md §2c); a snapshot run
    /// keeps it too, for the region's stock (M5.48).
    region: Option<RegionLog>,
    /// The part's threads (oracle.md §2c item 4), checked at the start of the run.
    threads: Vec<ThreadSpec>,
    /// A laser program's input and its burning pieces (oracle.md §2b).
    laser: Option<LaserRun>,
}

/// A laser program's state in a run.
#[derive(Clone)]
pub(crate) struct LaserRun {
    input: LaserInput,
    pieces: Vec<BurnPiece>,
    /// The drawing's wrap onto a cylinder (M7.22): its pieces are then in the unrolled plane.
    wrap: Option<crate::laser_rotary::Wrap>,
    /// The part, stock and workpiece-frame fixtures turned into the machine frame, by angle
    /// (M7.22), built on a rotary setup's first move.
    frames: Option<crate::laser_rotary::MachineFrames>,
}

impl<'a> Run<'a> {
    /// `checks: false` builds a run for stock snapshots only ([`stock_snapshots`],
    /// [`crate::StockPlayer`]): it skips the closed-mesh check, the exact part, the rapid checks
    /// and the per-feed fixture and exact checks, none of which changes the stock. On a rotary
    /// setup it builds the tri-dexel stock without the checks' data ([`RotaryRun::checks`]
    /// `None`), and decides which moves turn a joint as the checking run does, so both cut the
    /// same moves (M6.10).
    pub(crate) fn new(
        input: InputRef<'a>,
        tol: &Tolerances,
        col: &mut Collector,
        checks: bool,
        cancel: &Cancel,
    ) -> Run<'a> {
        Run::new_with(input, tol, col, checks, cancel, None)
    }

    /// [`Run::new`] for a laser program (oracle.md §2b) when `laser` is given: no stock model
    /// (a laser removes nothing the oracle models), the reader in laser mode, and the laser's
    /// checks in place of the cutter's.
    pub(crate) fn new_with(
        input: InputRef<'a>,
        tol: &Tolerances,
        col: &mut Collector,
        checks: bool,
        cancel: &Cancel,
        laser: Option<LaserInput>,
    ) -> Run<'a> {
        let bad = |col: &mut Collector, m: String| {
            col.push(Finding::new(code::INVALID_INPUT, Severity::Block, m));
        };
        let mut ok = true;
        let l = &input.limits;
        if !(fin(l.max_cut_feed) && l.max_cut_feed > 0.0) {
            bad(
                col,
                format!("max_cut_feed {} must be finite and above 0", l.max_cut_feed),
            );
            ok = false;
        }
        if !(fin(l.rpm_min) && fin(l.rpm_max) && 0.0 <= l.rpm_min && l.rpm_min <= l.rpm_max) {
            bad(
                col,
                format!(
                    "spindle range {} to {} rpm is invalid",
                    l.rpm_min, l.rpm_max
                ),
            );
            ok = false;
        }
        for a in &l.axes {
            let lim_ok = a.min.is_none_or(fin) && a.max.is_none_or(fin);
            let order_ok = match (a.min, a.max) {
                (Some(lo), Some(hi)) => lo <= hi,
                _ => true,
            };
            if !(lim_ok && order_ok && fin(a.max_feed) && a.max_feed > 0.0) {
                bad(col, format!("axis {} limits are invalid", a.name));
                ok = false;
            }
        }
        if l.wcs_origin.is_some_and(|o| !o.is_finite()) {
            bad(col, "wcs_origin is not finite".to_owned());
            ok = false;
        }
        let e = &input.expect;
        for (name, v) in [
            ("allowance_xy", e.allowance_xy),
            ("allowance_z", e.allowance_z),
            ("scallop_max", e.scallop_max),
        ] {
            if !(fin(v) && (0.0..1e4).contains(&v)) {
                bad(
                    col,
                    format!("{name} {v} must be finite, 0 or more and below 1e4 mm"),
                );
                ok = false;
            }
        }
        let clearance_z = match e.clearance {
            Clearance::Plane { z } if fin(z) => Some(z),
            Clearance::Plane { z } => {
                bad(col, format!("clearance plane z {z} is not finite"));
                ok = false;
                None
            }
            Clearance::Cylinder { .. } => None,
        };
        let cylinder = match e.clearance {
            Clearance::Plane { .. } => None,
            Clearance::Cylinder {
                point,
                axis,
                radius,
                unit_body_in_fixtures,
            } => match clearance_cylinder(&input, point, axis, radius, tol.height_noise_mm) {
                Ok(c) => {
                    if !unit_body_in_fixtures {
                        col.push(Finding::new(
                            code::UNSUPPORTED_AXIS_MODE,
                            Severity::Block,
                            "the input does not state that its fixtures carry the rotary unit's \
                             body (D44: housing and tailstock), so a rapid could pass through it \
                             unseen: rotary setups are verified only with the body among the \
                             machine-frame fixtures, or the statement that the unit has none",
                        ));
                    }
                    Some(c)
                }
                Err((code, m)) => {
                    col.push(Finding::new(code, Severity::Block, m));
                    if code == code::INVALID_INPUT {
                        ok = false;
                    }
                    None
                }
            },
        };
        // Keep-down rapids (M2h.15): the stated clearance, at least the owner's minimum.
        let keep_down = match e.rapid_policy {
            RapidPolicy::Retract => None,
            RapidPolicy::KeepDown { clearance: c } if !(fin(c) && c > 0.0) => {
                bad(
                    col,
                    format!("the keep-down clearance {c} mm is not a finite value above 0"),
                );
                ok = false;
                None
            }
            RapidPolicy::KeepDown { clearance: c } => {
                // The keep-down rule is judged against a plane clearance only: under the
                // clearance cylinder (M6.6) a rapid's height is the cylinder's, and no low rapid
                // there is verified.
                if matches!(e.clearance, Clearance::Cylinder { .. }) {
                    col.push(
                        Finding::new(
                            code::UNSUPPORTED_AXIS_MODE,
                            Severity::Block,
                            "keep-down rapids on a rotary setup (the clearance cylinder) are not \
                             verified yet",
                        )
                        .value(c),
                    );
                }
                if c < tol.rapid_keep_down_min_mm {
                    col.push(
                        Finding::new(
                            code::RAPID_CLEARANCE,
                            Severity::Block,
                            format!(
                                "the keep-down rapids keep {c} mm from the stock, less than the \
                                 {} mm the owner allows",
                                tol.rapid_keep_down_min_mm
                            ),
                        )
                        .value(c)
                        .limit(tol.rapid_keep_down_min_mm),
                    );
                }
                Some(c)
            }
        };
        let mut vertices = 0usize;
        for r in &e.ignore_regions {
            vertices = vertices.saturating_add(r.points().len());
            if !r.is_valid() {
                bad(
                    col,
                    "an ignore region needs finite points (at least 3 for a polygon, 2 for a tab), \
                     a finite positive tab radius and a finite top; a triangular tab also a \
                     finite base below its top"
                        .to_owned(),
                );
                ok = false;
            }
        }
        if vertices > crate::input::MAX_IGNORE_VERTICES {
            bad(
                col,
                format!(
                    "the ignore regions have {vertices} points, more than {}",
                    crate::input::MAX_IGNORE_VERTICES
                ),
            );
            ok = false;
        }
        // Per-face coverage is judged on a rotary setup's rays only; on a table it would be
        // checked and then ignored (review of #604): refused, never dropped.
        if e.faces.is_some() && matches!(e.clearance, Clearance::Plane { .. }) {
            col.push(Finding::new(
                code::UNSUPPORTED,
                Severity::Block,
                "faces (`expect.faces`) are judged on a rotary setup only: a table setup's \
                 coverage is not reported per face",
            ));
        }
        if let Some(ids) = &e.faces
            && ids.len() != input.part.triangle_count()
        {
            bad(
                col,
                format!(
                    "the faces name {} triangles, the part has {}",
                    ids.len(),
                    input.part.triangle_count()
                ),
            );
            ok = false;
        }
        if let Some(mask) = &e.target_triangles {
            let n = input.part.triangle_count();
            if mask.len() != n {
                bad(
                    col,
                    format!(
                        "the target triangles name {} triangles, the part has {n}",
                        mask.len()
                    ),
                );
                ok = false;
            } else if !mask.iter().any(|&t| t) {
                bad(
                    col,
                    "the target triangles name none of the part's triangles: nothing would be \
                     judged for leftover"
                        .to_owned(),
                );
                ok = false;
            }
        }
        if !input.start.is_finite() {
            bad(col, "start position is not finite".to_owned());
            ok = false;
        }
        let mut obstacles = Vec::new();
        for (i, f) in input.fixtures.iter().enumerate() {
            let boxed = f.min.is_finite()
                && f.max.is_finite()
                && f.min.x <= f.max.x
                && f.min.y <= f.max.y
                && f.min.z <= f.max.z;
            if !boxed {
                bad(col, format!("fixture {i} ({}) is not a finite box", f.name));
                ok = false;
                continue;
            }
            let shift = match f.frame {
                FixtureFrame::Workpiece => Some(Vec3::ZERO),
                FixtureFrame::Machine => l.wcs_origin,
            };
            let Some(o) = shift else {
                col.push(Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!(
                        "fixture {i} ({}) is in machine coordinates, and the WCS origin in machine coordinates is unknown",
                        f.name
                    ),
                ));
                continue;
            };
            obstacles.push(Obstacle {
                index: i,
                name: f.name.clone(),
                min: f.min - o,
                max: f.max - o,
            });
        }
        let mut tools = BTreeMap::new();
        for (&n, t) in &input.tools {
            if t.number != n {
                bad(col, format!("tool listed as T{n} has number {}", t.number));
                ok = false;
                continue;
            }
            match ToolModel::from_tool(t) {
                Ok(tm) => {
                    tools.insert(n, tm);
                }
                Err(m) => {
                    bad(col, format!("tool T{n}: {m}"));
                    ok = false;
                }
            }
        }
        // Part: size cap and the closed-mesh check.
        let mut part_closed = false;
        let mut exact = None;
        if input.part.triangle_count() > MAX_TRIANGLES {
            bad(
                col,
                format!("the part has more than {MAX_TRIANGLES} triangles"),
            );
            ok = false;
        } else if checks {
            match first_open_edge(&input.part) {
                Some(e) => {
                    let mid = (e.a + e.b) * 0.5;
                    col.push(
                        Finding::new(
                            code::PART_NOT_CLOSED,
                            Severity::Block,
                            format!(
                                "the part mesh is not closed: edge {} to {} of triangle {} is used by {} triangle(s), not 2",
                                e.a, e.b, e.triangle, e.uses
                            ),
                        )
                        .point(mid.x, mid.y, mid.z)
                        .detail(format!("triangle {}", e.triangle)),
                    );
                }
                None => {
                    part_closed = true;
                    exact = Some(ExactPart::new(&input.part));
                }
            }
        }
        // Stock model, with the largest tool (or shank) radius as margin.
        let margin = tools
            .values()
            .map(|t| t.shape.radius().max(t.shape.shank_radius()))
            .fold(0.0f64, f64::max);
        let res = input.resolution;
        let laser = match laser {
            Some(l) => match l.check() {
                Ok(()) => Some(LaserRun {
                    input: l,
                    pieces: Vec::new(),
                    wrap: None,
                    frames: None,
                }),
                Err(m) => {
                    bad(col, format!("laser: {m}"));
                    ok = false;
                    // The run still reads as a laser program, so no cutter is simulated.
                    Some(LaserRun {
                        input: l,
                        pieces: Vec::new(),
                        wrap: None,
                        frames: None,
                    })
                }
            },
            None => None,
        };
        // A rotary setup is judged on the tri-dexel stock (M6.8, D68), never the heightmap.
        let hm = if laser.is_some() || cylinder.is_some() {
            None
        } else {
            match Heightmap::from_stock(
                &input.stock,
                &res,
                margin,
                tol.cell_cap,
                &tol.cell_coarsening_mm,
            ) {
                Ok(h) => {
                    if h.coarsened {
                        col.push(
                        Finding::new(
                            code::GRID_COARSENED,
                            Severity::Warn,
                            format!(
                                "the stock needs more than {} cells at {} mm; the grid uses {} mm cells",
                                tol.cell_cap, res.cell, h.grid.cell
                            ),
                        )
                        .value(h.grid.cell)
                        .limit(res.cell),
                    );
                    }
                    Some(h)
                }
                Err(u) => {
                    col.push(Finding::new(u.code, Severity::Block, u.message));
                    None
                }
            }
        };
        let fine = (checks && hm.is_some() && tools.values().any(|t| t.shape.cone().is_some()))
            .then(|| FineLog::new(tol.cell_vbit_engraver_mm, tol.cell_cap));
        let mills: BTreeMap<u32, crate::thread::MillShape> = input
            .tools
            .iter()
            .filter(|(n, _)| tools.get(n).is_some_and(|t| t.thread))
            .filter_map(|(&n, t)| {
                crate::profile::thread_mill_data(t)
                    .and_then(|d| d.shape().ok())
                    .map(|sh| (n, sh))
            })
            .collect();
        // A snapshot run logs it too: the region's stock is a snapshot's (M5.48).
        let region = (hm.is_some() && !mills.is_empty()).then(|| {
            RegionLog::new(
                tol.cell_thread_mm,
                tol.cell_cap,
                tol.dexel_intervals_max,
                mills,
            )
        });
        // The holder stacks of the tools with holder data (M6.9 on a rotary setup, M6.21 on a
        // table); unusable data is refused.
        let mut holder_pieces = BTreeMap::new();
        if checks && laser.is_none() {
            for (&n, t) in &input.tools {
                match crate::holder::pieces(t, 0.0) {
                    Ok(p) if !p.is_empty() => {
                        holder_pieces.insert(n, p);
                    }
                    Ok(_) => {}
                    Err(m) => col.push(Finding::new(code::INVALID_INPUT, Severity::Block, m)),
                }
            }
        }
        // A snapshot run builds the rotary stock too, without the checks' data (M6.10).
        let rotary = if laser.is_none() && cylinder.is_some() {
            // What the tri-dexel path does not judge yet is refused by name (rule 2).
            let mut refuse = |what: &str| {
                col.push(Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!("{what} on a rotary setup is not judged yet"),
                ));
            };
            if tools.values().any(|t| t.thread) {
                refuse("a thread mill (its thread region is judged on table setups only)");
            }
            if tools.values().any(|t| t.shape.cone().is_some()) {
                refuse("a cone cutter (its fine tiles are judged on table setups only)");
            }
            if !e.ignore_regions.is_empty() {
                refuse("an ignore region or a profile tab (a height-field region)");
            }
            match TriDexel::from_stock_capped(
                &input.stock,
                &res,
                margin,
                tol.tridexel_rays_max,
                &tol.cell_coarsening_mm,
                tol.dexel_intervals_max,
            ) {
                Ok(tdx) => {
                    if tdx.coarsened {
                        col.push(
                            Finding::new(
                                code::GRID_COARSENED,
                                Severity::Warn,
                                format!(
                                    "the stock needs more than {} tri-dexel rays at {} mm; the rays use {} mm",
                                    tol.tridexel_rays_max, res.cell, tdx.grid.cell
                                ),
                            )
                            .value(tdx.grid.cell)
                            .limit(res.cell),
                        );
                    }
                    // The holder stacks (M6.9; read once, above) and the machine-frame fixtures as
                    // solids for them.
                    let checks_data = checks.then(|| {
                        let pieces = holder_pieces.clone();
                        let mut machine_solids = Vec::new();
                        for o in obstacles.iter().filter(|o| {
                            input
                                .fixtures
                                .get(o.index)
                                .is_some_and(|f| f.frame == FixtureFrame::Machine)
                        }) {
                            // A fixture the holder cannot be judged against is reported, never
                            // dropped (review of #605, N1).
                            match crate::turned::box_mesh(o.min, o.max) {
                                Some(m) => machine_solids.push((o.index, ExactPart::new(&m))),
                                None => col.push(Finding::new(
                                    code::INVALID_INPUT,
                                    Severity::Block,
                                    format!(
                                        "fixture {}: its box cannot be built for the holder check",
                                        o.index
                                    ),
                                )),
                            }
                        }
                        RotaryChecks {
                            turned: TurnedCache::new(
                                part_closed.then(|| input.part.clone()),
                                obstacles
                                    .iter()
                                    .filter(|o| {
                                        input
                                            .fixtures
                                            .get(o.index)
                                            .is_some_and(|f| f.frame == FixtureFrame::Workpiece)
                                    })
                                    .map(|o| (o.index, o.min, o.max))
                                    .collect(),
                            ),
                            pieces,
                            machine_solids,
                        }
                    });
                    Some(RotaryRun {
                        tdx,
                        removed: 0.0,
                        changed: None,
                        checks: checks_data,
                    })
                }
                Err(u) => {
                    col.push(Finding::new(u.code, Severity::Block, u.message));
                    None
                }
            }
        } else {
            None
        };
        // A table setup's holder check (M6.21): the stacks, every fixture as a solid, and the
        // stock's top, above which no column ever rises (the heightmap only goes down).
        let table_holder = match (&hm, rotary.is_none() && !holder_pieces.is_empty()) {
            (Some(h), true) => Some(TableHolder {
                stock_top: h
                    .heights()
                    .iter()
                    .map(|&z| f64::from(z))
                    .fold(f64::NEG_INFINITY, f64::max),
                pieces: holder_pieces,
                fixtures: {
                    // Reported, never dropped, as on the rotary path (review of #608, N1).
                    let mut solids = Vec::new();
                    for o in &obstacles {
                        match crate::turned::box_mesh(o.min, o.max) {
                            Some(m) => solids.push((o.index, ExactPart::new(&m))),
                            None => col.push(Finding::new(
                                code::INVALID_INPUT,
                                Severity::Block,
                                format!(
                                    "fixture {}: its box cannot be built for the holder check",
                                    o.index
                                ),
                            )),
                        }
                    }
                    solids
                },
            }),
            _ => None,
        };
        let pb = input.part.bbox();
        let work = match input.stock {
            StockShape::Box { min, max } => (
                min.x.min(pb.min.x),
                max.x.max(pb.max.x),
                min.y.min(pb.min.y),
                max.y.max(pb.max.y),
            ),
            StockShape::Cylinder { .. } => (pb.min.x, pb.max.x, pb.min.y, pb.max.y),
        };
        Run {
            input,
            tol: tol.clone(),
            tools,
            hm,
            exact,
            part_closed,
            moves: Vec::new(),
            tagged: 0,
            spans: BTreeMap::new(),
            work,
            missing_axes: BTreeSet::new(),
            inputs_ok: ok,
            clearance_z,
            keep_down,
            cylinder,
            rotating: false,
            move_ends: None,
            fk_bound: 0.0,
            motion: Vec::new(),
            obstacles,
            used_tools: BTreeSet::new(),
            had_arcs: false,
            checks,
            changed: None,
            cancel: cancel.clone(),
            stopped: false,
            meter: None,
            fine,
            tri: None,
            rotary,
            table_holder,
            move_joints: None,
            region,
            threads: Vec::new(),
            laser,
        }
    }

    /// Sets the part's threads (oracle.md §2c item 4), with their checks: malformed data is
    /// `invalid_input`, an axis other than +Z `unsupported_axis_mode`.
    pub(crate) fn set_threads(&mut self, threads: &[ThreadSpec], col: &mut Collector) {
        for (n, t) in threads.iter().enumerate() {
            match t.check() {
                Ok(()) => self.threads.push(*t),
                Err(ThreadError::Invalid(m)) => {
                    col.push(Finding::new(
                        code::INVALID_INPUT,
                        Severity::Block,
                        format!("thread {n}: {m}"),
                    ));
                    self.inputs_ok = false;
                }
                Err(ThreadError::Axis(m)) => {
                    col.push(Finding::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        Severity::Block,
                        format!("thread {n}: {m}"),
                    ));
                    self.inputs_ok = false;
                }
            }
        }
    }

    /// A checkpoint: whether the run has been cancelled (it then stays stopped).
    #[track_caller]
    fn stop(&mut self) -> bool {
        if !self.stopped && self.cancel.check().is_err() {
            self.stopped = true;
        }
        self.stopped
    }

    /// `Err(Cancelled)` once a checkpoint has found the token set; checks it once more.
    #[track_caller]
    pub(crate) fn go(&mut self) -> Result<(), Cancelled> {
        if self.stop() { Err(Cancelled) } else { Ok(()) }
    }

    /// The machine the oracle reads with: the job's start position and WCS origin.
    pub(crate) fn machine(&self) -> gcode::Machine {
        let chain = &self.input.kinematics;
        let has = |l: &str| {
            chain
                .joints()
                .iter()
                .any(|j| j.name.trim().eq_ignore_ascii_case(l))
        };
        let rot = |l: &str| has(l).then_some(0.0);
        gcode::Machine {
            start: Joints {
                xyz: self.input.start,
                a: rot("A"),
                b: rot("B"),
                c: rot("C"),
            },
            wcs_origin: self.input.limits.wcs_origin,
        }
    }

    /// Reads a program as the oracle does: strictly, with the target dialect's profile.
    pub(crate) fn read(&self, text: &[u8]) -> Result<gcode::Program, gcode::Diagnostic> {
        let (profile, limits) = self.reading();
        gcode::read(text, &profile, &self.machine(), &limits)
    }

    /// The profile and limits the oracle reads with: the target dialect's, strictly.
    pub(crate) fn reading(&self) -> (gcode::Profile, gcode::Limits) {
        let profile = gcode::Profile {
            strict: true,
            laser: self.laser.is_some(),
            ..self.input.dialect.clone()
        };
        let limits = gcode::Limits {
            max_warnings: 100_000,
            ..gcode::Limits::default()
        };
        (profile, limits)
    }

    /// The stock model, if the run has one.
    pub(crate) fn stock(&self) -> Option<&Heightmap> {
        self.hm.as_ref()
    }

    /// The bytes the run's stock models hold ([`crate::StockPlayer::memory_bytes`]): the
    /// heightmap, the tri-dexel (a rotary setup's, or the agreement check's), and the thread
    /// region's log and kept tiles.
    pub(crate) fn memory_bytes(&self) -> usize {
        let hm = self.hm.as_ref().map_or(0, Heightmap::memory_bytes);
        let rot = self.rotary.as_ref().map_or(0, |r| r.tdx.memory_bytes());
        let tri = self.tri.as_ref().map_or(0, |t| t.model.memory_bytes());
        let region = self.region.as_ref().map_or(0, RegionLog::memory_bytes);
        hm.saturating_add(rot)
            .saturating_add(tri)
            .saturating_add(region)
    }

    /// The thread region's stock after the moves run so far ([`RegionLog::stock`]); `None`
    /// when no thread mill has cut.
    pub(crate) fn region_stock(
        &mut self,
        cancel: &Cancel,
        budget: &mut RegionBudget,
    ) -> Result<Option<RegionStock>, RegionStop> {
        if self.rotary.is_some() {
            return Ok(None); // the region is judged on table setups only
        }
        let input = self.input.clone();
        match &mut self.region {
            Some(r) => r.stock(&input.stock, cancel, budget),
            None => Ok(None),
        }
    }

    /// The tri-dexel stock of a rotary setup (M6.8, M6.10).
    pub(crate) fn tri_dexel(&self) -> Option<&TriDexel> {
        self.rotary.as_ref().map(|r| &r.tdx)
    }

    /// The box every tri-dexel ray whose intervals changed passes through, since this was last
    /// called ([`RotaryRun::cut`]); then it forgets it.
    pub(crate) fn take_tri_changed(&mut self) -> Option<(Vec3, Vec3)> {
        self.rotary.as_mut().and_then(|r| r.changed.take())
    }

    /// [`RegionLog::take_changed`] of the run's region.
    pub(crate) fn take_region_changed(&mut self) -> Option<RegionRect> {
        self.region.as_mut().and_then(RegionLog::take_changed)
    }

    /// The rectangle of the run's region tiles ([`RegionLog::rect`]).
    pub(crate) fn region_rect(&self) -> Option<RegionRect> {
        self.region.as_ref().and_then(RegionLog::rect)
    }

    /// [`RegionLog::mark_changed`] of the run's region, if it has one.
    pub(crate) fn mark_region_changed(&mut self, r: RegionRect) {
        if let Some(g) = self.region.as_mut() {
            g.mark_changed(r);
        }
    }

    /// Runs one file; returns its removed volume and move count.
    fn file(&mut self, fi: usize, file: &ProgramFile, col: &mut Collector) -> (f64, u64) {
        let program = match self.read(&file.text) {
            Ok(p) => p,
            Err(d) => {
                let c = if d.code == gcode::code::UNSUPPORTED_AXIS_MODE {
                    code::UNSUPPORTED_AXIS_MODE
                } else {
                    code::PARSE_ERROR
                };
                col.push(
                    Finding::new(c, Severity::Block, d.message.clone())
                        .at_line(fi, d.line, d.column)
                        .detail(d.code),
                );
                return (0.0, 0);
            }
        };
        for w in &program.warnings {
            let (c, s) = if BLOCKING_WARNINGS.contains(&w.code) {
                (code::UNSUPPORTED_CONSTRUCT, Severity::Block)
            } else {
                (code::GCODE_WARNING, Severity::Warn)
            };
            col.push(
                Finding::new(c, s, w.message.clone())
                    .at_line(fi, w.line, w.column)
                    .detail(w.code),
            );
        }
        let mut st = self.begin_file(fi, file, col);
        st.axis_set = program.axis_set;
        st.rotary_set = program.rotary_set;
        for ev in &program.events {
            if self.stop() {
                break;
            }
            self.event(&mut st, ev, col);
        }
        // A laser program that ends without M2/M30 must still leave the beam off (§2b).
        if self.laser.is_some() && !st.ended && st.spindle_on && st.rpm > 0.0 {
            let (line, column) = program.events.last().map_or((0, 0), |e| (e.line, e.column));
            col.push(
                Finding::new(
                    code::BEAM_ON_AT_END,
                    Severity::Block,
                    format!(
                        "the file ends with the beam on (S{}): turn it off with M5 or S0",
                        st.rpm
                    ),
                )
                .at_line(fi, line, column),
            );
        }
        (st.removed, st.moves)
    }

    /// The state at the start of a file: the tool named for it, or the job's only tool.
    pub(crate) fn begin_file(
        &mut self,
        fi: usize,
        file: &ProgramFile,
        col: &mut Collector,
    ) -> FileState {
        let mut st = FileState {
            fi,
            tool: None,
            units: false,
            plane: false,
            distance: false,
            first_motion: true,
            spindle_on: false,
            rpm: 0.0,
            removed: 0.0,
            moves: 0,
            tool_warned: false,
            index: 0,
            axis_set: [None; 3],
            rotary_set: [None; 3],
            ended: false,
            arc_chords_reported: false,
        };
        match file.tool {
            Some(t) => match self.tools.get(&t) {
                Some(tm) => {
                    st.tool = Some(*tm);
                    self.used_tools.insert(t);
                }
                None => col.push(
                    Finding::new(
                        code::UNKNOWN_TOOL,
                        Severity::Block,
                        format!(
                            "file {} is for T{t}, which has no tool definition",
                            file.name
                        ),
                    )
                    .at_line(fi, 0, 0)
                    .value(f64::from(t)),
                ),
            },
            None if self.tools.len() == 1 => {
                st.tool = self.tools.values().next().copied();
                self.used_tools.extend(self.tools.keys().copied());
            }
            None => {}
        }
        st
    }

    pub(crate) fn event(&mut self, st: &mut FileState, ev: &gcode::Event, col: &mut Collector) {
        let (fi, line, column) = (st.fi, ev.line, ev.column);
        let at = |f: Finding| f.at_line(fi, line, column);
        match &ev.kind {
            EventKind::Mode(Mode::Units(_)) => st.units = true,
            EventKind::Mode(Mode::Plane(_)) => st.plane = true,
            EventKind::Mode(Mode::Distance(_)) => st.distance = true,
            EventKind::Mode(_) => {}
            EventKind::Spindle { rpm, dir } => {
                st.spindle_on = *dir != SpindleDir::Off;
                st.rpm = *rpm;
                if let Some(lz) = &self.laser {
                    // S is the beam's power on the controller's scale (§2b).
                    let p = *rpm / lz.input.s_full;
                    if st.spindle_on && *rpm > 0.0 && !lz.input.power_ok(p) {
                        let i = &lz.input;
                        let (lo, hi) = (
                            i.power_min.max(i.head.power_min),
                            i.power_max.min(i.head.power_max),
                        );
                        col.push(
                            at(Finding::new(
                                code::POWER_LIMIT,
                                Severity::Block,
                                format!(
                                    "S{rpm} commands {p} of full power (S{} = full power), outside the range {lo} to {hi} of the machine and the laser head",
                                    i.s_full
                                ),
                            ))
                            .value(p)
                            .limit(if p < lo { lo } else { hi }),
                        );
                    }
                    st.index = st.index.saturating_add(1);
                    return;
                }
                let l = &self.input.limits;
                if st.spindle_on && !(l.rpm_min <= *rpm && *rpm <= l.rpm_max) {
                    col.push(
                        at(Finding::new(
                            code::RPM_LIMIT,
                            Severity::Block,
                            format!(
                                "S{rpm} is outside the spindle range {} to {} rpm",
                                l.rpm_min, l.rpm_max
                            ),
                        ))
                        .value(*rpm)
                        .limit(if *rpm < l.rpm_min {
                            l.rpm_min
                        } else {
                            l.rpm_max
                        }),
                    );
                }
            }
            EventKind::ToolChange { t } => {
                st.tool = self.tools.get(t).copied();
                st.tool_warned = false;
                if st.tool.is_some() {
                    self.used_tools.insert(*t);
                }
                if st.tool.is_none() {
                    col.push(
                        at(Finding::new(
                            code::UNKNOWN_TOOL,
                            Severity::Block,
                            format!("T{t} has no tool definition"),
                        ))
                        .value(f64::from(*t)),
                    );
                    st.tool_warned = true;
                }
            }
            EventKind::Rapid { from, to } => self.motion(st, ev, from, to, None, None, col),
            EventKind::Linear {
                from,
                to,
                f,
                feed_mode,
            } => self.motion(st, ev, from, to, Some((*f, *feed_mode)), None, col),
            EventKind::Arc {
                from,
                to,
                center,
                normal,
                ccw,
                turns,
                f,
                feed_mode,
            } => {
                self.arc_chords(st, ev, col);
                match ArcPath::new(from.xyz, to.xyz, *center, *normal, *ccw, *turns) {
                    Ok(arc) => {
                        self.motion(st, ev, from, to, Some((*f, *feed_mode)), Some(&arc), col)
                    }
                    Err(m) => {
                        self.preamble(st, ev, col);
                        self.envelope(st, ev, to, col);
                        col.push(at(Finding::new(code::INVALID_INPUT, Severity::Block, m)));
                    }
                }
            }
            // G28/G30 motion: the W-G28 block finding covers it; the rapid to the intermediate
            // point came before as a Rapid event and was checked like any rapid.
            EventKind::ReferenceMove { .. }
            | EventKind::StoreReference { .. }
            | EventKind::Dwell { .. }
            | EventKind::Coolant { .. }
            | EventKind::Stop(_)
            | EventKind::Message(_) => {}
            EventKind::End(_) => {
                if self.laser.is_some() && st.spindle_on && st.rpm > 0.0 {
                    col.push(at(Finding::new(
                        code::BEAM_ON_AT_END,
                        Severity::Block,
                        format!(
                            "the program ends with the beam on (S{}): turn it off with M5 or S0 first",
                            st.rpm
                        ),
                    )));
                }
                st.ended = true;
            }
        }
        st.index = st.index.saturating_add(1);
    }

    /// The start of a file is unknown (oracle.md §2 step 2, "Start position"): the operator
    /// has just loaded a tool, and the text cannot say where the machine stands. Until the
    /// program has set an axis itself, the reader's value for it is `VerifyInput::start`, an
    /// assumption. A move that begins while X, Y or Z is still unset is verified only when it
    /// cannot depend on the assumption: a straight move along Z alone that ends on or above the
    /// clearance plane at a programmed height, or a straight move in XY alone on or above the
    /// clearance plane at a programmed height. Anything else is the `block` finding
    /// `start_unknown`: its path on the machine is not the path the oracle would simulate.
    fn start_known(
        &self,
        st: &FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        straight: bool,
        col: &mut Collector,
    ) {
        let set = |i: usize, upto: usize| {
            st.axis_set
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|k| k < upto)
        };
        let before = [0, 1, 2].map(|i| set(i, st.index));
        if before.iter().all(|&k| k) {
            return;
        }
        let after = [0, 1, 2].map(|i| set(i, st.index.saturating_add(1)));
        let (f, t) = (from.xyz, to.xyz);
        // An axis moves when its reading changes, or when the move sets it for the first time
        // (from an unknown place to the programmed one).
        let moves = [
            f.x != t.x || (after[0] && !before[0]),
            f.y != t.y || (after[1] && !before[1]),
            f.z != t.z || (after[2] && !before[2]),
        ];
        let (xy_moves, z_moves) = (moves[0] || moves[1], moves[2]);
        // Under the clearance cylinder (M6.6) the start is its top: rotary joints start at 0, so
        // the tool axis is +Z and the tangent height is the cylinder's top.
        let on_clearance = |z: f64| {
            self.clearance_z.is_some_and(|cz| z >= cz)
                || self
                    .cylinder
                    .is_some_and(|c| z >= c.point.z + c.radius - self.tol.height_noise_mm)
        };
        let along_z = !xy_moves && after[2] && on_clearance(t.z);
        let in_xy = xy_moves && !z_moves && before[2] && on_clearance(t.z);
        if straight && (along_z || in_xy) {
            return;
        }
        let unset: Vec<&str> = [(0, "X"), (1, "Y"), (2, "Z")]
            .iter()
            .filter(|(i, _)| !before.get(*i).copied().unwrap_or(false))
            .map(|(_, n)| *n)
            .collect();
        col.push(
            Finding::new(
                code::START_UNKNOWN,
                Severity::Block,
                format!(
                    "the move starts where the program has not set {}: the machine may stand anywhere when a file starts. Before every axis is set, only a move along Z to the clearance plane or above, or a move in XY there, can be verified",
                    unset.join(", ")
                ),
            )
            .at_line(st.fi, ev.line, ev.column)
            .point(t.x, t.y, t.z)
            .detail(format!("unset {}", unset.join(""))),
        );
    }

    /// An arc for a controller that cuts it as line segments to an accuracy the machine does
    /// not state (D94): the cut arc may lie inside the part by an amount nobody knows, so the
    /// gouge check cannot hold for it. A block at the file's first arc.
    fn arc_chords(&self, st: &mut FileState, ev: &gcode::Event, col: &mut Collector) {
        let d = &self.input.dialect;
        if !self.checks || st.arc_chords_reported || !d.arc_chords || d.arc_tolerance_mm.is_some() {
            return;
        }
        st.arc_chords_reported = true;
        let setting = d
            .arc_tolerance_setting
            .map(|s| format!("; state the controller's `{s}` there"))
            .unwrap_or_default();
        col.push(
            Finding::new(
                code::ARC_TOLERANCE,
                Severity::Block,
                format!(
                    "the {} controller cuts arcs as line segments and the machine states no arc \
                     tolerance (`controller.arc_tolerance_mm`{setting}): a cut arc could lie \
                     inside the part by an amount the verifier cannot know",
                    d.id
                ),
            )
            .at_line(st.fi, ev.line, ev.column)
            .limit(self.tol.gouge_mm),
        );
    }

    fn preamble(&self, st: &mut FileState, ev: &gcode::Event, col: &mut Collector) {
        if !st.first_motion {
            return;
        }
        st.first_motion = false;
        let mut missing = Vec::new();
        if !st.units {
            missing.push("units (G20/G21)");
        }
        if !st.plane {
            missing.push("plane (G17/G18/G19)");
        }
        if !st.distance {
            missing.push("distance mode (G90/G91)");
        }
        if !missing.is_empty() {
            col.push(
                Finding::new(
                    code::PREAMBLE,
                    Severity::Block,
                    format!(
                        "the first motion comes before the preamble sets {}",
                        missing.join(", ")
                    ),
                )
                .at_line(st.fi, ev.line, ev.column),
            );
        }
    }

    fn envelope(&mut self, st: &FileState, ev: &gcode::Event, to: &Joints, col: &mut Collector) {
        let vals = [
            ('X', Some(to.xyz.x), 0usize),
            ('Y', Some(to.xyz.y), 1),
            ('Z', Some(to.xyz.z), 2),
            ('A', to.a, 3),
            ('B', to.b, 3),
            ('C', to.c, 3),
        ];
        for (name, v, k) in vals {
            let Some(v) = v else { continue };
            let Some(ax) = self
                .input
                .limits
                .axes
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(&name))
            else {
                if self.missing_axes.insert(name) {
                    col.push(
                        Finding::new(
                            code::INVALID_INPUT,
                            Severity::Block,
                            format!("the program moves axis {name}, which has no limits"),
                        )
                        .at_line(st.fi, ev.line, ev.column),
                    );
                }
                continue;
            };
            let origin = self.input.limits.wcs_origin;
            // A rotary value is a machine value (M6.6): the WCS origin offsets X, Y and Z only,
            // so the rotary range is judged absolutely, with or without `wcs_origin`.
            let offset = match (origin, k) {
                (_, 3) => Some(0.0),
                (Some(o), 0) => Some(o.x),
                (Some(o), 1) => Some(o.y),
                (Some(o), 2) => Some(o.z),
                (Some(_), _) => Some(0.0),
                (None, _) => None,
            };
            match offset {
                Some(off) => {
                    let mv = v + off;
                    let lo = ax.min.unwrap_or(f64::NEG_INFINITY);
                    let hi = ax.max.unwrap_or(f64::INFINITY);
                    if mv < lo || mv > hi {
                        col.push(
                            Finding::new(
                                code::ENVELOPE,
                                Severity::Block,
                                format!("axis {name} moves to {mv} (machine), outside its travel {lo} to {hi}"),
                            )
                            .at_line(st.fi, ev.line, ev.column)
                            .point(to.xyz.x, to.xyz.y, to.xyz.z)
                            .value(mv)
                            .limit(if mv < lo { lo } else { hi }),
                        );
                    }
                }
                None => {
                    let e = self
                        .spans
                        .entry(name)
                        .or_insert((v, v, st.fi, ev.line, ev.column));
                    if v < e.0 || v > e.1 {
                        e.0 = e.0.min(v);
                        e.1 = e.1.max(v);
                        e.2 = st.fi;
                        e.3 = ev.line;
                        e.4 = ev.column;
                    }
                }
            }
        }
    }

    /// Without `wcs_origin`: the span of each axis against its travel, plus a warning.
    fn envelope_spans(&self, col: &mut Collector) {
        if self.input.limits.wcs_origin.is_some() || self.spans.is_empty() {
            return;
        }
        col.push(Finding::new(
            code::ENVELOPE_SPAN_ONLY,
            Severity::Warn,
            "the WCS origin in machine coordinates is unknown: only the span of each axis was checked against its travel",
        ));
        for (name, &(lo, hi, fi, line, column)) in &self.spans {
            let Some(ax) = self
                .input
                .limits
                .axes
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(name))
            else {
                continue;
            };
            if let (Some(a), Some(b)) = (ax.min, ax.max)
                && hi - lo > b - a
            {
                col.push(
                    Finding::new(
                        code::ENVELOPE,
                        Severity::Block,
                        format!(
                            "axis {name} spans {} ({lo} to {hi}), more than its travel {}",
                            hi - lo,
                            b - a
                        ),
                    )
                    .at_line(fi, line, column)
                    .value(hi - lo)
                    .limit(b - a),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn motion(
        &mut self,
        st: &mut FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        feed: Option<(f64, FeedMode)>,
        arc: Option<&ArcPath>,
        col: &mut Collector,
    ) {
        let (fi, line, column) = (st.fi, ev.line, ev.column);
        let at = |f: Finding| f.at_line(fi, line, column);
        self.preamble(st, ev, col);
        self.envelope(st, ev, to, col);
        if self.checks {
            self.start_known(st, ev, from, to, arc.is_none(), col);
        }
        if let Some(arc) = arc {
            // The arc's bounding box: its extreme points as well as its end (oracle.md §2 step 2).
            for p in arc.extremes() {
                self.envelope(st, ev, &Joints { xyz: p, ..*to }, col);
            }
        }
        st.moves = st.moves.saturating_add(1);
        let d = to.xyz - from.xyz;
        // Path length and, per axis, the largest share of the tip feed it takes.
        let (len, shares) = match arc {
            Some(arc) => (arc.length(), arc.axis_shares()),
            None => {
                let len = d.length();
                let share = |c: f64| if len > 0.0 { c.abs() / len } else { 0.0 };
                (len, [share(d.x), share(d.y), share(d.z)])
            }
        };
        // Static feed checks (oracle.md §2 step 2).
        if let Some((f, mode)) = feed {
            let rel = 1.0 + self.tol.feed_relative;
            let tip = match mode {
                FeedMode::PerMinute => f,
                FeedMode::InverseTime => f * len,
                FeedMode::PerRevolution => f * st.rpm,
            };
            if !(fin(f) && f > 0.0) {
                col.push(at(Finding::new(
                    code::FEED_MISSING,
                    Severity::Block,
                    "feed move without a feed rate",
                )));
            } else if len > 0.0 {
                let max = self.input.limits.max_cut_feed;
                if tip > max * rel {
                    col.push(
                        at(Finding::new(
                            code::FEED_LIMIT,
                            Severity::Block,
                            format!("cutting feed {tip} mm/min is above the machine's max_cut_feed {max}"),
                        ))
                        .point(to.xyz.x, to.xyz.y, to.xyz.z)
                        .value(tip)
                        .limit(max),
                    );
                }
                for (name, share) in [('X', shares[0]), ('Y', shares[1]), ('Z', shares[2])] {
                    let Some(ax) = self
                        .input
                        .limits
                        .axes
                        .iter()
                        .find(|a| a.name.eq_ignore_ascii_case(&name))
                    else {
                        continue;
                    };
                    let v = share * tip;
                    if v > ax.max_feed * rel {
                        col.push(
                            at(Finding::new(
                                code::FEED_LIMIT,
                                Severity::Block,
                                format!("axis {name} feed component {v} mm/min is above its max_feed {}", ax.max_feed),
                            ))
                            .value(v)
                            .limit(ax.max_feed)
                            .detail(format!("axis {name}")),
                        );
                    }
                }
            }
        }
        // Every run decides "rotating" alike, so a snapshot run cuts what the checking run cuts
        // (review of #609, B2); a snapshot run's findings are discarded.
        let sets_angle = match self.cylinder {
            Some(cyl) => self.rotary_known(st, ev, &cyl, from, to, col),
            None => false,
        };
        // Rotary motion: a rapid that turns a rotary joint under the clearance cylinder is
        // judged (`rapid`, M6.6), a feed move on the tri-dexel stock (M7.6), and a laser
        // program's move for its beam (M7.8); anything else that turns one is refused. The move
        // that first sets an angle turns the joint from wherever it stood (D66).
        let rotating = sets_angle || from.a != to.a || from.b != to.b || from.c != to.c;
        if rotating {
            let why = if arc.is_some() {
                Some("a rotary joint moves in an arc, which is not verified")
            } else if self.cylinder.is_none() {
                Some(
                    "a rotary joint moves under a plane clearance: rotary work needs the \
                     clearance cylinder (architecture §12.1)",
                )
            } else if self.laser.is_some() {
                // A laser program's rotary moves are read (M7.8): `laser_motion` judges the
                // beam and refuses the geometric checks by name.
                None
            } else if self.rotary.is_none()
                && self
                    .input
                    .fixtures
                    .iter()
                    .any(|f| f.frame == FixtureFrame::Machine)
            {
                Some(
                    "a rotary joint moves beside a machine-frame fixture or a rotary unit's body: \
                     machine-frame fixtures during a rotation are judged from M6.8",
                )
            } else if feed.is_some() && self.rotary.is_none() {
                Some(
                    "a rotary joint moves in a feed move without the tri-dexel stock that judges \
                     it (M7.6)",
                )
            } else {
                None
            };
            if let Some(why) = why {
                col.push(at(Finding::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    Severity::Block,
                    why,
                )));
                return;
            }
        }
        self.rotating = rotating;
        self.move_joints = Some((*from, *to));
        self.move_ends = if rotating {
            match (
                fk::pose_of(&self.input.kinematics, from),
                fk::pose_of(&self.input.kinematics, to),
            ) {
                (Ok(a), Ok(b)) => Some((a, b)),
                (Err(e), _) | (_, Err(e)) => {
                    col.push(at(Finding::new(
                        code::INVALID_INPUT,
                        Severity::Block,
                        e.to_string(),
                    )));
                    return;
                }
            }
        } else {
            None
        };
        // A feed move that turns a rotary joint (M7.6): its timing, and its sweep below.
        let mut turning = None;
        if rotating && let Some((f, mode)) = feed {
            if sets_angle {
                col.push(at(Finding::new(
                    code::START_UNKNOWN,
                    Severity::Block,
                    "a feed move sets the rotary angle: it turns the joint from wherever it \
                     stood, which the program does not say (D66)",
                )));
                return;
            }
            let chain = &self.input.kinematics;
            let line = fk::values(chain, from)
                .and_then(|a| fk::values(chain, to).map(|b| (a, b)))
                .map_err(|e| e.to_string())
                .and_then(|(a, b)| JointLine::new(chain, &a, &b));
            match line {
                Ok(jl) => {
                    self.turning_timing(st, ev, from, to, f, mode, &jl, col);
                    turning = Some(jl);
                }
                Err(m) => {
                    col.push(at(Finding::new(
                        code::UNSUPPORTED_AXIS_MODE,
                        Severity::Block,
                        m,
                    )));
                    return;
                }
            }
        } else if self.checks
            && let Some((f, FeedMode::InverseTime)) = feed
        {
            self.inverse_time_record(st, ev, from, to, f, len, shares, arc);
        }
        if self.laser.is_some() {
            // Whether the part stands turned at either end (M7.8): the laser checks of the
            // head, the fixtures and the track read the joints' XYZ as workpiece points with
            // the head along +Z, which holds only where the forward kinematics is the identity
            // (exactly, at a rotary angle of 0).
            let chain = &self.input.kinematics;
            let plain = |j: &Joints| {
                fk::pose_of(chain, j)
                    .is_ok_and(|p| p.p == j.xyz && p.axis == pathcraft_geom::UnitVec3::Z)
            };
            // A rotary joint the program has not commanded yet stands anywhere (D66), the
            // move that first commands it included: the part's frame is unknown there.
            let unset = [
                (from.a.is_some(), st.rotary_set[0]),
                (from.b.is_some(), st.rotary_set[1]),
                (from.c.is_some(), st.rotary_set[2]),
            ]
            .iter()
            .any(|&(on, set)| on && set.is_none_or(|i| st.index <= i));
            let turned = if unset {
                Some(PartFrame::Unknown)
            } else if rotating || !plain(from) || !plain(to) {
                Some(PartFrame::Turned)
            } else {
                None
            };
            // On a rotary setup every move whose angle is known is judged in the machine frame
            // (M7.22), the moves at A0 among them.
            if turned != Some(PartFrame::Unknown) && self.cylinder.is_some() {
                self.laser_rotary_motion(st, ev, from, to, feed.is_some(), arc, rotating, col);
                return;
            }
            self.laser_motion(st, ev, from, to, feed.is_some(), arc, turned, col);
            return;
        }
        let Some(tool) = st.tool else {
            if !st.tool_warned {
                st.tool_warned = true;
                col.push(at(Finding::new(
                    code::UNKNOWN_TOOL,
                    Severity::Block,
                    "motion without a known tool: select one with M6, name it for the file, or give exactly one tool",
                )));
            }
            return;
        };
        if !self.inputs_ok {
            return;
        }
        // Joint-space pieces: the move itself, or the chords of the arc with the descent angle
        // of their stretch of arc.
        let mut pieces: Vec<(Joints, Joints, Option<f64>)> = Vec::new();
        let mut grow = 0.0;
        match arc {
            None => pieces.push((*from, *to, None)),
            Some(arc) => {
                let cell = self
                    .hm
                    .as_ref()
                    .map_or(self.input.resolution.cell, |h| h.grid.cell);
                let eps = self.tol.arc_chord_cell_fraction * cell;
                let k = match arc.chord_count(eps) {
                    Ok(k) => k,
                    Err(m) => {
                        col.push(at(Finding::new(code::UNSUPPORTED, Severity::Block, m)));
                        return;
                    }
                };
                let Some(lin) = self.linear_map(from) else {
                    col.push(at(Finding::new(
                        code::INVALID_INPUT,
                        Severity::Block,
                        "the kinematic chain cannot place this arc",
                    )));
                    return;
                };
                self.had_arcs = true;
                grow = eps;
                let angles = arc.chord_angles(k);
                for w in angles.windows(2) {
                    let (Some(&ta), Some(&tb)) = (w.first(), w.get(1)) else {
                        continue;
                    };
                    let descent = arc
                        .descent_candidates(ta, tb)
                        .into_iter()
                        .map(|t| arc.peak(t, &|x| descent_deg(lin(arc.tangent(x)))))
                        .fold(f64::NEG_INFINITY, f64::max);
                    pieces.push((
                        Joints {
                            xyz: arc.point(ta),
                            ..*from
                        },
                        Joints {
                            xyz: arc.point(tb),
                            ..*from
                        },
                        Some(descent),
                    ));
                }
            }
        }
        let tag = if feed.is_some() {
            let tag = u32::try_from(self.tagged.saturating_add(1)).unwrap_or(u32::MAX);
            if self.tagged < u32::MAX as usize {
                self.tagged += 1;
                if self.checks {
                    self.moves.push((fi, line, column));
                }
            }
            tag
        } else {
            0
        };
        if let Some(m) = &mut self.meter {
            m.current = (fi, line, column);
        }
        let mut found: Vec<Finding> = Vec::new();
        let input = self.input.clone();
        let chain = &input.kinematics;
        if let Some(jl) = turning {
            if self.checks {
                self.machine_fixtures(&tool, from, to, true, 0.0, &mut found);
            }
            self.turning_feed(st, &tool, &jl, tag, &mut found);
            dedup_worst(&mut found);
            for f in found {
                col.push(at(f));
            }
            return;
        }
        // A thread mill's feed move goes to the thread region as its exact path (oracle.md
        // §2c item 3): a line, or a G17 arc as its helix. Its tool axis must be +Z, and an arc
        // must map to the workpiece frame unchanged (no rotary joint moves it).
        if tool.thread
            && feed.is_some()
            && let Some(region) = &mut self.region
        {
            let mut bad = |m: String| {
                col.push(at(Finding::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    Severity::Block,
                    m,
                )));
            };
            let place = |j: &Joints| -> Option<Pose> {
                let v = fk::values(chain, j).ok()?;
                fk::subdivide(chain, &v, &v, 0.0)
                    .ok()?
                    .first()
                    .map(|s| s.from)
            };
            let plus_z = |p: &Pose| {
                let a = p.axis.get();
                a.x.abs() < 1e-12 && a.y.abs() < 1e-12 && a.z > 0.0
            };
            match arc {
                None => {
                    let segs = fk::values(chain, from).and_then(|a| {
                        fk::values(chain, to).and_then(|b| fk::subdivide(chain, &a, &b, 0.0))
                    });
                    match segs {
                        Ok(segs) => {
                            for sg in segs {
                                if !(plus_z(&sg.from) && plus_z(&sg.to)) {
                                    bad("a thread mill with a tool axis other than +Z".into());
                                    return;
                                }
                                let (a, b) = (sg.from.p, sg.to.p);
                                region.record_mill(
                                    tool.number,
                                    MillPath::Line([a.x, a.y, a.z], [b.x, b.y, b.z]),
                                    tag,
                                    st.spindle_on,
                                    tool.max_ramp_deg,
                                );
                            }
                        }
                        Err(e) => {
                            col.push(at(Finding::new(
                                code::INVALID_INPUT,
                                Severity::Block,
                                e.to_string(),
                            )));
                            return;
                        }
                    }
                }
                Some(arc) => {
                    let same = |j: &Joints| {
                        place(j).is_some_and(|p| {
                            plus_z(&p)
                                && (p.p.x - j.xyz.x).abs() < 1e-9
                                && (p.p.y - j.xyz.y).abs() < 1e-9
                                && (p.p.z - j.xyz.z).abs() < 1e-9
                        })
                    };
                    match arc.z_helix() {
                        Some((h, drift)) if same(from) && same(to) => {
                            region.record_mill(
                                tool.number,
                                MillPath::Helix(h, drift),
                                tag,
                                st.spindle_on,
                                tool.max_ramp_deg,
                            );
                        }
                        Some(_) => {
                            bad(
                                "a thread mill's arc on a machine whose joints move the part"
                                    .into(),
                            );
                            return;
                        }
                        None => {
                            bad("a thread mill's arc outside the XY plane (G17)".into());
                            return;
                        }
                    }
                }
            }
        }
        for (ja, jb, descent) in pieces {
            // A rotary move is subdivided in joint space, as the controller interpolates it,
            // until its pose path lies within cell/20 of the pieces (oracle.md §2 step 1b).
            let bound = if self.rotating {
                let cell = self
                    .hm
                    .as_ref()
                    .map_or(self.input.resolution.cell, |h| h.grid.cell);
                self.tol.arc_chord_cell_fraction * cell
            } else {
                0.0
            };
            self.fk_bound = self.fk_bound.max(bound);
            // Machine-frame fixtures on a rotary setup (M6.8): the tool is +Z in machine
            // coordinates and its tip is the joints' XYZ, untouched by the rotation.
            if self.checks && self.rotary.is_some() {
                self.machine_fixtures(&tool, &ja, &jb, feed.is_some(), grow, &mut found);
            }
            let seg = match (fk::values(chain, &ja), fk::values(chain, &jb)) {
                (Ok(a), Ok(b)) => match fk::subdivide(chain, &a, &b, bound) {
                    Ok(s) => s,
                    Err(e @ fk::FkError::TooManyPieces) => {
                        col.push(at(Finding::new(
                            code::UNSUPPORTED,
                            Severity::Block,
                            format!("{e}: the rotary move cannot be judged"),
                        )));
                        return;
                    }
                    Err(e) => {
                        col.push(at(Finding::new(
                            code::INVALID_INPUT,
                            Severity::Block,
                            e.to_string(),
                        )));
                        return;
                    }
                },
                (Err(e), _) | (_, Err(e)) => {
                    col.push(at(Finding::new(
                        code::INVALID_INPUT,
                        Severity::Block,
                        e.to_string(),
                    )));
                    return;
                }
            };
            for s in seg {
                // A long move (an arc of many chords, a long line split by the kinematics)
                // checks between its pieces.
                if self.stop() {
                    return;
                }
                let stop = match feed {
                    None => self.rapid(&tool, &s, &mut found),
                    Some(_) => self.feed(st, &tool, &s, tag, grow, descent, &mut found),
                };
                if stop {
                    break;
                }
            }
        }
        // An arc reports each check once, at its worst chord.
        if arc.is_some() {
            dedup_worst(&mut found);
        }
        for f in found {
            col.push(at(f));
        }
    }

    /// A laser program's move (oracle.md §2b): no cutter is simulated. A rapid with the beam
    /// on is `beam_on_rapid`; the head must stay out of the part (`head_contact`), a feed move
    /// along its path (exact), a rapid over its dog-leg box at the lower height; a feed move
    /// with the beam on is logged, as its chords for an arc, for the track judgement.
    #[allow(clippy::too_many_arguments)]
    fn laser_motion(
        &mut self,
        st: &mut FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        feed: bool,
        arc: Option<&ArcPath>,
        turned: Option<PartFrame>,
        col: &mut Collector,
    ) {
        let (fi, line, column) = (st.fi, ev.line, ev.column);
        let at = |f: Finding| f.at_line(fi, line, column);
        let Some(lz) = &self.laser else {
            return;
        };
        let burning = st.spindle_on && st.rpm > 0.0;
        // A move with the part turned or its angle unknown (M7.8): the beam is judged as on
        // any move (a rapid with it on is `beam_on_rapid`; the power and the end are judged at
        // their own events), and the geometric checks are refused by name: the head against
        // the part and the fixtures, and the burnt track and coverage against the drawing,
        // which lies in the WCS XY plane. Its burning pieces are not added to the track.
        if let Some(frame) = turned {
            if !feed && burning {
                let f = Finding::new(
                    code::BEAM_ON_RAPID,
                    Severity::Block,
                    format!(
                        "a rapid with the beam on (S{}): turn it off with S0 or M5 before every rapid",
                        st.rpm
                    ),
                );
                // The focus at the move's end in the workpiece frame, where the part's frame
                // is known.
                let end = match frame {
                    PartFrame::Turned => fk::pose_of(&self.input.kinematics, to).ok(),
                    PartFrame::Unknown => None,
                };
                col.push(at(match end {
                    Some(p) => f.point(p.p.x, p.p.y, p.p.z),
                    None => f,
                }));
            }
            col.push(at(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                match frame {
                    PartFrame::Turned => {
                        "a laser program's move with the part turned: the head against the \
                         part and the fixtures, and the burnt track and coverage against the \
                         drawing, are not judged on a rotary move yet (M7.8)"
                    }
                    PartFrame::Unknown => {
                        "a laser program's move before the program commands every rotary \
                         joint (D66): the part may stand at any angle, so the head against the \
                         part and the fixtures, and the burnt track and coverage against the \
                         drawing, cannot be judged (M7.8)"
                    }
                },
            )));
            return;
        }
        let noise = self.tol.height_noise_mm;
        let focus = lz.input.head.focus_distance;
        let (a, b) = (from.xyz, to.xyz);
        // Fixtures: the head's column, from `focus_distance` above the focus up, touches no
        // keep-out box (exactly, as a cutter's column does; §2 step 3).
        let r = lz.input.head.spot_d / 2.0;
        let head = ToolColumn {
            radius: r,
            flute_length: 0.0,
            shank_radius: r,
        };
        let up = Vec3::new(0.0, 0.0, focus);
        for o in &self.obstacles {
            let hit = if feed {
                o.feed_contact(&head, a + up, b + up)
            } else {
                o.rapid_contact(&head, a + up, b + up)
            };
            if let Some(h) = hit {
                col.push(at(fixture_finding(
                    o,
                    &h,
                    if feed { "feed" } else { "rapid" },
                )));
            }
        }
        if !feed {
            if burning {
                col.push(
                    at(Finding::new(
                        code::BEAM_ON_RAPID,
                        Severity::Block,
                        format!(
                            "a rapid with the beam on (S{}): turn it off with S0 or M5 before every rapid",
                            st.rpm
                        ),
                    ))
                    .point(b.x, b.y, b.z),
                );
            }
            if let Some(ex) = &self.exact {
                let r = lz.input.head.spot_d / 2.0;
                let low = a.z.min(b.z) + focus;
                if let Some(top) = crate::laser::part_top_in_box(
                    ex,
                    a.x.min(b.x) - r,
                    a.x.max(b.x) + r,
                    a.y.min(b.y) - r,
                    a.y.max(b.y) + r,
                ) && top > low + noise
                {
                    col.push(
                        at(Finding::new(
                            code::HEAD_CONTACT,
                            Severity::Block,
                            format!(
                                "the laser head, {focus} mm above the focus, passes {} mm below the part's top under this rapid",
                                top - low
                            ),
                        ))
                        .point(b.x, b.y, b.z)
                        .value(top - low)
                        .limit(0.0),
                    );
                }
            }
            return;
        }
        // The pieces: the move, or the chords of an arc (every point of the arc within the
        // chord error of its chord, stated in the report).
        let mut pieces: Vec<(Vec3, Vec3)> = Vec::new();
        match arc {
            None => pieces.push((a, b)),
            Some(arc) => {
                let eps = self.tol.arc_chord_cell_fraction * self.input.resolution.cell;
                match arc.chord_count(eps) {
                    Ok(k) => {
                        self.had_arcs = true;
                        let angles = arc.chord_angles(k);
                        for w in angles.windows(2) {
                            if let (Some(&ta), Some(&tb)) = (w.first(), w.get(1)) {
                                pieces.push((arc.point(ta), arc.point(tb)));
                            }
                        }
                    }
                    Err(m) => {
                        col.push(at(Finding::new(code::UNSUPPORTED, Severity::Block, m)));
                        return;
                    }
                }
            }
        }
        let mut worst: Option<(f64, Vec3)> = None;
        if let Some(ex) = &self.exact {
            for &(pa, pb) in &pieces {
                if let Some((d, p)) = crate::laser::head_depth(ex, &lz.input, pa, pb, noise)
                    && worst.is_none_or(|w| d > w.0)
                {
                    worst = Some((d, p));
                }
            }
        }
        if let Some((d, p)) = worst {
            col.push(
                at(Finding::new(
                    code::HEAD_CONTACT,
                    Severity::Block,
                    format!(
                        "the laser head, {focus} mm above the focus, reaches {d} mm into the part"
                    ),
                ))
                .point(p.x, p.y, p.z)
                .value(d)
                .limit(0.0),
            );
        }
        if burning && let Some(lz) = &mut self.laser {
            for (pa, pb) in pieces {
                lz.pieces.push(BurnPiece {
                    a: pa,
                    b: pb,
                    file: fi,
                    line,
                    column,
                });
            }
        }
    }

    /// A laser program's move on a rotary setup (M7.22; [`crate::laser_rotary`]): judged in the
    /// machine frame at the move's angle, where the head is M5's, along +Z with its focus at
    /// the joints' XYZ. A rapid that turns the joint holds the head's lowest point on or beyond
    /// the clearance cylinder (D64); a feed move that turns it is split into pieces, each judged
    /// at the angle of its middle with the head grown by the pieces' bound. The head is judged
    /// against the part, the stock (a box as a solid, a cylinder in closed form) and the
    /// fixtures. A burning feed move adds its track: on the WCS XY plane at an angle of 0
    /// exactly, else in the unrolled plane of the wrapped drawing; without a wrap, or where the
    /// focus leaves the line straight above the axis or follows an arc, the track is refused by
    /// name.
    #[allow(clippy::too_many_arguments)]
    fn laser_rotary_motion(
        &mut self,
        st: &mut FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        feed: bool,
        arc: Option<&ArcPath>,
        rotating: bool,
        col: &mut Collector,
    ) {
        let (fi, line, column) = (st.fi, ev.line, ev.column);
        let at = |f: Finding| f.at_line(fi, line, column);
        let input = self.input.clone();
        let chain = &input.kinematics;
        let Some(cyl) = self.cylinder else { return };
        let Some(lz) = &self.laser else { return };
        let (r, focus, spot_ok) = (
            lz.input.head.spot_d / 2.0,
            lz.input.head.focus_distance,
            lz.input.check().is_ok(),
        );
        let burning = st.spindle_on && st.rpm > 0.0;
        let noise = self.tol.height_noise_mm;
        let refuse = |m: String| {
            at(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                m,
            ))
        };
        let (Some(rot), Ok(va), Ok(vb), Ok(p0), Ok(p1)) = (
            chain.single_part_rotary(),
            fk::values(chain, from),
            fk::values(chain, to),
            fk::pose_of(chain, from),
            fk::pose_of(chain, to),
        ) else {
            col.push(refuse(
                "a laser program's move the oracle cannot place: the machine needs one \
                 part-side rotary joint (architecture §12.1)"
                    .to_owned(),
            ));
            return;
        };
        let (Some(joint), Some(&t0), Some(&t1)) =
            (chain.joints().get(rot), va.get(rot), vb.get(rot))
        else {
            return;
        };
        let pathcraft_kin::JointKind::Rotary { pivot, .. } = joint.kind else {
            return;
        };
        let k = joint.dir.get();
        if !feed && burning {
            col.push(
                at(Finding::new(
                    code::BEAM_ON_RAPID,
                    Severity::Block,
                    format!(
                        "a rapid with the beam on (S{}): turn it off with S0 or M5 before every rapid",
                        st.rpm
                    ),
                ))
                .point(p1.p.x, p1.p.y, p1.p.z),
            );
        }
        if !self.inputs_ok || !spot_ok {
            return;
        }
        let up = Vec3::new(0.0, 0.0, focus);
        let head = ToolColumn {
            radius: r,
            flute_length: 0.0,
            shank_radius: r,
        };
        let (a, b) = (from.xyz, to.xyz);
        let mut found: Vec<Finding> = Vec::new();
        // Machine-frame fixtures do not turn: judged on the joints, exactly (§2 step 3).
        for o in &self.obstacles {
            let machine = input
                .fixtures
                .get(o.index)
                .is_some_and(|f| f.frame == FixtureFrame::Machine);
            if !machine {
                continue;
            }
            let hit = if feed {
                o.feed_contact(&head, a + up, b + up)
            } else {
                o.rapid_contact(&head, a + up, b + up)
            };
            if let Some(h) = hit {
                found.push(fixture_finding(o, &h, if feed { "feed" } else { "rapid" }));
            }
        }
        if !feed && rotating {
            // D64 for a laser: the head's lowest point, `focus_distance` above the focus along
            // the tool axis, on or beyond the cylinder at the move's lower end.
            match (cyl.height(&p0), cyl.height(&p1)) {
                (Some(h0), Some(h1)) => {
                    let low = h0.min(h1) + focus;
                    if low < cyl.radius - noise {
                        let p = if h0 <= h1 { p0.p } else { p1.p };
                        found.push(
                            Finding::new(
                                code::RAPID_CLEARANCE,
                                Severity::Block,
                                format!(
                                    "rapid turns a rotary joint with the laser head's lowest point {low} mm above the rotary axis along the tool axis, inside the clearance cylinder (safe_r {})",
                                    cyl.radius
                                ),
                            )
                            .point(p.x, p.y, p.z)
                            .value(low)
                            .limit(cyl.radius),
                        );
                    }
                }
                _ => found.push(Finding::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    Severity::Block,
                    "a tool axis not perpendicular to the rotary axis: only such axes are \
                     judged against the clearance cylinder (architecture §12.1)",
                )),
            }
            dedup_worst(&mut found);
            for f in found {
                col.push(at(f));
            }
            return;
        }
        // The material at the move's angle, built once per angle.
        let part = self.part_closed.then(|| input.part.clone());
        let stock = match input.stock {
            StockShape::Box { min, max } => crate::laser_rotary::StockBody::Box { min, max },
            StockShape::Cylinder {
                base,
                axis,
                radius,
                length,
            } => crate::laser_rotary::StockBody::Cylinder {
                base,
                axis: axis.get(),
                radius,
                length,
            },
        };
        let wp_fixtures = self.workpiece_fixtures();
        let eps = self.tol.arc_chord_cell_fraction * input.resolution.cell;
        let Some(lz) = &mut self.laser else { return };
        let frames = lz.frames.get_or_insert_with(|| {
            crate::laser_rotary::MachineFrames::new(k, pivot, part, stock, wp_fixtures)
        });
        let names: Vec<String> = input.fixtures.iter().map(|f| f.name.clone()).collect();
        let fname = |i: usize| names.get(i).cloned().unwrap_or_default();
        let z = pathcraft_geom::UnitVec3::Z;
        if !feed {
            let frame = match frames.at(t0) {
                Ok(f) => f,
                Err(m) => {
                    col.push(at(Finding::new(code::UNSUPPORTED, Severity::Block, m)));
                    return;
                }
            };
            let low = a.z.min(b.z) + focus;
            let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
            let over =
                |ex: &ExactPart| crate::laser::part_top_in_box(ex, x0 - r, x1 + r, y0 - r, y1 + r);
            let back = |q: Vec3| frame.turn.back(q);
            let mut head_hit = |what: &str, depth: f64| {
                let q = back(Vec3::new(b.x, b.y, b.z));
                found.push(
                    Finding::new(
                        code::HEAD_CONTACT,
                        Severity::Block,
                        format!(
                            "the laser head, {focus} mm above the focus, passes {depth} mm below the top of the {what} under this rapid"
                        ),
                    )
                    .point(q.x, q.y, q.z)
                    .value(depth)
                    .limit(0.0)
                    .detail(what.to_owned()),
                );
            };
            if let Some(ex) = &frame.part
                && let Some(top) = over(ex)
                && top > low + noise
            {
                head_hit("part", top - low);
            }
            if let Some(ex) = &frame.stock_box
                && let Some(top) = over(ex)
                && top > low + noise
            {
                head_hit("stock", top - low);
            }
            if let Some(sc) = frame.stock_cylinder
                && let Some(d) =
                    crate::laser_rotary::cylinder_box_depth(sc, (x0, x1, y0, y1), low, r, noise)
            {
                head_hit("stock", d);
            }
            for (i, ex) in &frame.fixtures {
                if let Some(top) = over(ex)
                    && top > low
                {
                    found.push(
                        Finding::new(
                            code::FIXTURE_CONTACT,
                            Severity::Block,
                            format!(
                                "rapid: the laser head reaches {} mm below the top of fixture {i} ({})",
                                top - low,
                                fname(*i)
                            ),
                        )
                        .value(top - low)
                        .limit(0.0),
                    );
                }
            }
            dedup_worst(&mut found);
            for f in found {
                col.push(at(f));
            }
            return;
        }
        // Feed pieces in machine coordinates: (start, end, angle, growth).
        let mut pieces: Vec<(Vec3, Vec3, f64, f64)> = Vec::new();
        if rotating {
            let phi = (t1 - t0).abs() * (m::PI / 180.0);
            let n = (cyl.radius * phi / (2.0 * eps)).ceil();
            if !(n.is_finite() && n <= fk::MAX_PIECES as f64) {
                col.push(at(Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!(
                        "the move turns the part too far to be judged in at most {} pieces within {eps} mm",
                        fk::MAX_PIECES
                    ),
                )));
                return;
            }
            let n = (n as usize).max(1);
            let g = cyl.radius * phi / (2.0 * n as f64);
            self.fk_bound = self.fk_bound.max(g);
            for i in 0..n {
                let (s0, s1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                let sm = 0.5 * (s0 + s1);
                pieces.push((a + (b - a) * s0, a + (b - a) * s1, t0 + (t1 - t0) * sm, g));
            }
        } else if let Some(arc) = arc {
            match arc.chord_count(eps) {
                Ok(kc) => {
                    self.had_arcs = true;
                    for w in arc.chord_angles(kc).windows(2) {
                        if let (Some(&ta), Some(&tb)) = (w.first(), w.get(1)) {
                            pieces.push((arc.point(ta), arc.point(tb), t0, eps));
                        }
                    }
                }
                Err(msg) => {
                    col.push(at(Finding::new(code::UNSUPPORTED, Severity::Block, msg)));
                    return;
                }
            }
        } else {
            pieces.push((a, b, t0, 0.0));
        }
        let Some(lz) = &mut self.laser else { return };
        let Some(frames) = lz.frames.as_mut() else {
            return;
        };
        for &(pa, pb, theta, g) in &pieces {
            let frame = match frames.at(theta) {
                Ok(f) => f,
                Err(msg) => {
                    found.push(Finding::new(code::UNSUPPORTED, Severity::Block, msg));
                    break;
                }
            };
            let lift = Vec3::new(0.0, 0.0, focus - g);
            let column = CutterShape::Flat {
                radius: r + g,
                flute_length: 1e6,
                shank_radius: r + g,
            };
            let seg = PoseSegment {
                from: Pose::new(pa + lift, z),
                to: Pose::new(pb + lift, z),
            };
            let mut head_hit = |what: &str, depth: f64, q: Vec3| {
                let q = frame.turn.back(q - lift);
                found.push(
                    Finding::new(
                        code::HEAD_CONTACT,
                        Severity::Block,
                        format!(
                            "the laser head, {focus} mm above the focus, reaches {depth} mm into the {what}"
                        ),
                    )
                    .point(q.x, q.y, q.z)
                    .value(depth)
                    .limit(0.0)
                    .detail(what.to_owned()),
                );
            };
            for (what, ex) in [("part", &frame.part), ("stock", &frame.stock_box)] {
                if let Some(ex) = ex
                    && let Ok(Some(gg)) = ex.gouge(&column, &seg, noise)
                {
                    head_hit(what, gg.depth, gg.at);
                }
            }
            if let Some(sc) = frame.stock_cylinder
                && let Some((d, q)) =
                    crate::laser_rotary::cylinder_feed_depth(sc, pa + lift, pb + lift, r + g, noise)
            {
                head_hit("stock", d, q);
            }
            for (i, ex) in &frame.fixtures {
                if let Ok(Some(gg)) = ex.gouge(&column, &seg, 0.0) {
                    found.push(
                        Finding::new(
                            code::FIXTURE_CONTACT,
                            Severity::Block,
                            format!(
                                "feed: the laser head reaches {} mm into fixture {i} ({})",
                                gg.depth,
                                fname(*i)
                            ),
                        )
                        .value(gg.depth)
                        .limit(0.0),
                    );
                }
            }
        }
        // The track.
        if burning {
            let wrap = lz.wrap;
            // The WCS XY drawing holds where the forward kinematics is the identity, exactly
            // (an angle of 0, or of whole turns, M7.8).
            let z = pathcraft_geom::UnitVec3::Z;
            let plain = !rotating && p0.p == a && p1.p == b && p0.axis == z && p1.axis == z;
            match wrap {
                None if plain => {
                    for &(pa, pb, _, _) in &pieces {
                        lz.pieces.push(BurnPiece {
                            a: pa,
                            b: pb,
                            file: fi,
                            line,
                            column,
                        });
                    }
                }
                None => found.push(Finding::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    Severity::Block,
                    "the burnt track of a move with the part turned is judged only against a \
                     drawing wrapped onto the cylinder (M7.22), which this verification was not \
                     given",
                )),
                Some(_) if arc.is_some() => found.push(Finding::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    Severity::Block,
                    "the burnt track of an arc on a wrapped drawing is not judged",
                )),
                Some(w) => {
                    // The focus stands on the line straight above the axis in the machine
                    // frame (no offset across it, above it at both ends), exactly: there the
                    // beam, along +Z, meets the wrap cylinder at the focus's own angle. Off
                    // that line the beam meets the cylinder at another angle, which needs the
                    // focus on the surface (open), so the track is refused.
                    let across = k.cross(Vec3::new(0.0, 0.0, 1.0));
                    let (e0, h0) = ((a - pivot).dot(across), (a - pivot).z);
                    let (e1, h1) = ((b - pivot).dot(across), (b - pivot).z);
                    let same_ray = e0 == 0.0 && e1 == 0.0 && h0 > 0.0 && h1 > 0.0;
                    if same_ray {
                        let (u0, u1) = (w.unroll(p0.p), w.unroll(p1.p));
                        let turn = (t1 - t0) * (m::PI / 180.0) * k.dot(w.axis);
                        let s1 = u0.y + w.radius * turn;
                        lz.pieces.push(BurnPiece {
                            a: u0,
                            b: Vec3::new(u1.x, s1, u1.z),
                            file: fi,
                            line,
                            column,
                        });
                    } else {
                        found.push(Finding::new(
                            code::UNSUPPORTED_AXIS_MODE,
                            Severity::Block,
                            "the burnt track on a wrapped drawing is judged only with the focus on \
                             the line straight above the rotary axis, where the beam meets the \
                             wrap at the focus's own angle; off it, the focus would have to lie on \
                             the surface, which is not judged yet",
                        ));
                    }
                }
            }
        }
        dedup_worst(&mut found);
        for f in found {
            col.push(at(f));
        }
    }

    /// The timing of a feed move that turns a rotary joint (M7.6, oracle.md §2 step 2, "Rotary
    /// feeds"): its duration as the controller reads F (G93: `1/F`; G94 where the profile
    /// documents it: the XYZ distance over F, or the turn over F in degrees per minute for a
    /// rotary joint alone), each rotary joint's rate against its `max_feed`, and the move's
    /// record. The tip's speed in the workpiece frame is reported, not held to a limit:
    /// `max_cut_feed` limits the linear axes (the check in `motion`), and a limit on the tip
    /// is the owner's open question (M7.6).
    #[allow(clippy::too_many_arguments)]
    fn turning_timing(
        &mut self,
        st: &FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        f: f64,
        mode: FeedMode,
        jl: &JointLine,
        col: &mut Collector,
    ) {
        let at = |x: Finding| x.at_line(st.fi, ev.line, ev.column);
        if !(fin(f) && f > 0.0) {
            return; // `feed_missing`, above
        }
        let dxyz = (to.xyz - from.xyz).length();
        let turn = jl.change(jl.rotary()).abs();
        let minutes = match mode {
            FeedMode::InverseTime => 1.0 / f,
            FeedMode::PerMinute if self.input.dialect.rotary_feed_per_minute => {
                if dxyz > 0.0 {
                    dxyz / f
                } else {
                    turn / f
                }
            }
            FeedMode::PerMinute => {
                col.push(at(Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!(
                        "a G94 feed move that turns a rotary joint: the {} controller's \
                         documentation does not say which distance F is for, so the move cannot \
                         be timed; use G93",
                        self.input.dialect.id
                    ),
                )));
                return;
            }
            FeedMode::PerRevolution => {
                col.push(at(Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    "a feed move per revolution (G95) that turns a rotary joint is not verified",
                )));
                return;
            }
        };
        if !(minutes.is_finite() && minutes > 0.0) {
            return;
        }
        let rel = 1.0 + self.tol.feed_relative;
        let limits = &self.input.limits;
        let mut rates = BTreeMap::new();
        let mut found = Vec::new();
        for (i, j) in self.input.kinematics.joints().iter().enumerate() {
            let letter = j.name.trim().to_ascii_uppercase();
            let rate = jl.change(i).abs() / minutes;
            // The machine's limits entry for the axis; without one, the chain's own rate for
            // the joint, so a missing entry never skips the check.
            let max_feed = limits
                .axes
                .iter()
                .find(|a| letter.len() == 1 && letter.starts_with(a.name.to_ascii_uppercase()))
                .map_or((j.max_feed, " (the kinematic chain's)"), |ax| {
                    (ax.max_feed, "")
                });
            if j.is_rotary() && rate > max_feed.0 * rel {
                found.push(
                    Finding::new(
                        code::FEED_LIMIT,
                        Severity::Block,
                        format!(
                            "rotary axis {letter} turns at {rate} deg/min, above its max_feed {}{}",
                            max_feed.0, max_feed.1
                        ),
                    )
                    .value(rate)
                    .limit(max_feed.0)
                    .detail(format!("axis {letter}")),
                );
            }
            rates.insert(letter, rate);
        }
        let (lo, hi) = jl.speed_range();
        let (vmin, vmax) = (lo / minutes, hi / minutes);
        let length = jl.length();
        for x in found {
            col.push(at(x));
        }
        if !self.checks {
            return;
        }
        let eps = self.tol.arc_chord_cell_fraction * self.input.resolution.cell;
        let chain = &self.input.kinematics;
        let (path, path_error_mm) = match jl.path_count(eps, fk::MAX_PIECES) {
            Some(n) => {
                let path: Result<Vec<_>, _> = (0..=n)
                    .map(|i| jl.pose(chain, i as f64 / n as f64).map(|p| path_point(&p)))
                    .collect();
                match path {
                    Ok(p) => (p, Ok(jl.path_bound(n))),
                    Err(e) => (Vec::new(), Err(e.to_string())),
                }
            }
            None => (
                Vec::new(),
                Err(format!(
                    "the path needs more than {} poses within {eps} mm",
                    fk::MAX_PIECES
                )),
            ),
        };
        self.motion.push(crate::report::MoveRecord {
            file: st.fi,
            line: ev.line,
            column: ev.column,
            feed_mode: feed_mode_name(mode),
            f,
            minutes,
            tip_length_mm: length,
            tip_speed_mm_min: length / minutes,
            tip_speed_min_mm_min: vmin,
            tip_speed_max_mm_min: vmax,
            tip_speed_spread: crate::report::spread(vmin, vmax, length / minutes),
            joint_rates: rates,
            path,
            path_error_mm: path_error_mm.as_ref().ok().copied(),
            path_missing: path_error_mm.err(),
        });
    }

    /// The record of an inverse-time feed move that turns no rotary joint (M7.6): its tip
    /// speed is its length times F throughout.
    #[allow(clippy::too_many_arguments)]
    fn inverse_time_record(
        &mut self,
        st: &FileState,
        ev: &gcode::Event,
        from: &Joints,
        to: &Joints,
        f: f64,
        len: f64,
        shares: [f64; 3],
        arc: Option<&ArcPath>,
    ) {
        if !(fin(f) && f > 0.0) {
            return;
        }
        let minutes = 1.0 / f;
        let speed = len * f;
        let mut rates = BTreeMap::new();
        for j in self.input.kinematics.joints() {
            let letter = j.name.trim().to_ascii_uppercase();
            let rate = match letter.as_str() {
                "X" => shares[0] * speed,
                "Y" => shares[1] * speed,
                "Z" => shares[2] * speed,
                _ => 0.0,
            };
            rates.insert(letter, rate);
        }
        let chain = &self.input.kinematics;
        let eps = self.tol.arc_chord_cell_fraction * self.input.resolution.cell;
        let (points, path_error_mm): (Vec<Joints>, Result<f64, String>) = match arc {
            None => (vec![*from, *to], Ok(0.0)),
            Some(arc) => match arc.chord_count(eps) {
                Ok(k) => (
                    arc.chord_angles(k)
                        .into_iter()
                        .map(|t| Joints {
                            xyz: arc.point(t),
                            ..*from
                        })
                        .collect(),
                    Ok(eps),
                ),
                Err(m) => (Vec::new(), Err(m)),
            },
        };
        let path: Vec<_> = points
            .iter()
            .filter_map(|j| fk::pose_of(chain, j).ok())
            .map(|p| path_point(&p))
            .collect();
        self.motion.push(crate::report::MoveRecord {
            file: st.fi,
            line: ev.line,
            column: ev.column,
            feed_mode: feed_mode_name(FeedMode::InverseTime),
            f,
            minutes,
            tip_length_mm: len,
            tip_speed_mm_min: speed,
            tip_speed_min_mm_min: speed,
            tip_speed_max_mm_min: speed,
            tip_speed_spread: crate::report::spread(speed, speed, speed),
            joint_rates: rates,
            path,
            path_error_mm: path_error_mm.as_ref().ok().copied(),
            path_missing: path_error_mm.err(),
        });
    }

    /// A feed move that turns a rotary joint, on the tri-dexel stock (M7.6; [`crate::turning`]):
    /// split evenly in joint space into the fewest pieces whose bound stays within the sweep
    /// tolerance (`arc_chord_cell_fraction · cell`, the arc chords' value), each swept as a
    /// straight move between its true tip positions at the tool axis of its middle, the checks
    /// with the cutter grown by the bound as on an arc's chords, and then the tool at the
    /// move's end pose. The descent angle of a piece is the steepest of its chord and the true
    /// tip's direction anywhere on it ([`JointLine::steepest`]).
    #[allow(clippy::too_many_arguments)]
    fn turning_feed(
        &mut self,
        st: &mut FileState,
        tool: &ToolModel,
        jl: &JointLine,
        tag: u32,
        found: &mut Vec<Finding>,
    ) {
        let input = self.input.clone();
        let chain = &input.kinematics;
        let Some(cyl) = self.cylinder else {
            return; // refused in `motion`
        };
        let pose = |s: f64| jl.pose(chain, s).map_err(|e| e.to_string());
        let ends = pose(0.0).and_then(|a| pose(1.0).map(|b| (a, b)));
        let (p0, p1) = match ends {
            Ok(e) => e,
            Err(m) => {
                found.push(Finding::new(code::INVALID_INPUT, Severity::Block, m));
                return;
            }
        };
        let (Some(h0), Some(h1)) = (cyl.height(&p0), cyl.height(&p1)) else {
            found.push(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                "a tool axis not perpendicular to the rotary axis: only such axes are judged \
                 against the clearance cylinder (architecture §12.1)",
            ));
            return;
        };
        // The tool's farthest point from its tip that can lie within the material cylinder.
        let reach = (cyl.radius - h0.min(h1)).max(0.0);
        let mut r = tool.shape.radius().max(tool.shape.shank_radius());
        if let Some(t) = input.tools.get(&tool.number)
            && let Ok(pieces) = crate::holder::pieces(t, 0.0)
        {
            for p in pieces.iter().filter(|p| p.z0 < reach) {
                r = r.max(p.rmax());
            }
        }
        let v = (reach * reach + r * r).sqrt();
        let cell = self
            .hm
            .as_ref()
            .map_or(self.input.resolution.cell, |h| h.grid.cell);
        let eps = self.tol.arc_chord_cell_fraction * cell;
        let Some(n) = jl.sweep_count(eps, v, fk::MAX_PIECES) else {
            found.push(Finding::new(
                code::UNSUPPORTED,
                Severity::Block,
                format!(
                    "the move turns the tool too far to be judged in at most {} pieces within \
                     {eps} mm",
                    fk::MAX_PIECES
                ),
            ));
            return;
        };
        let bound = jl.sweep_bound(n, v);
        self.fk_bound = self.fk_bound.max(bound);
        let plus_z = Vec3::new(0.0, 0.0, 1.0);
        let mut prev = p0;
        for i in 0..n {
            if self.stop() {
                return;
            }
            let (s0, s1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
            let next = if i + 1 == n { Ok(p1) } else { pose(s1) };
            let (next, mid) = match next.and_then(|b| pose(0.5 * (s0 + s1)).map(|m| (b, m))) {
                Ok(x) => x,
                Err(m) => {
                    found.push(Finding::new(code::INVALID_INPUT, Severity::Block, m));
                    return;
                }
            };
            let u = mid.axis;
            let descent = descent_along(next.p - prev.p, u.get())
                .max(jl.steepest(s0, s1, &|v| descent_along(v, plus_z)));
            let seg = PoseSegment {
                from: Pose::new(prev.p, u),
                to: Pose::new(next.p, u),
            };
            if self.feed(st, tool, &seg, tag, bound, Some(descent), found) {
                return;
            }
            prev = next;
        }
        // The tool at the move's end, at its own axis: the last piece cut it at the axis of
        // its middle, so a retract from here would meet a sliver of the bound's width the
        // true tool does not leave. A pose of the true path, so no bound.
        let end = PoseSegment { from: p1, to: p1 };
        self.feed(st, tool, &end, tag, 0.0, None, found);
    }

    /// The linear part of the forward kinematics at `at` (rotary joints held): joint-space
    /// directions to workpiece directions, for arc tangents.
    fn linear_map(&self, at: &Joints) -> Option<impl Fn(Vec3) -> Vec3 + use<>> {
        let chain = &self.input.kinematics;
        let p = |d: Vec3| -> Option<Vec3> {
            let j = Joints {
                xyz: at.xyz + d,
                ..*at
            };
            fk::pose_of(chain, &j).ok().map(|q| q.p)
        };
        let o = p(Vec3::ZERO)?;
        let ex = p(Vec3::new(1.0, 0.0, 0.0))? - o;
        let ey = p(Vec3::new(0.0, 1.0, 0.0))? - o;
        let ez = p(Vec3::new(0.0, 0.0, 1.0))? - o;
        Some(move |t: Vec3| ex * t.x + ey * t.y + ez * t.z)
    }

    /// A rotary joint may stand anywhere when a file starts (D66): in a rotary setup, until the
    /// program's first word for a rotary joint sets it, the angle is the reader's assumption
    /// (0), not the program's statement. Before that, only moves whose tip stays at or above
    /// the clearance cylinder's top (a height that does not depend on the angle, with the tool
    /// along machine Z) and moves along Z up to it are verified; the move that sets the angle
    /// may turn it without moving in X or Y. Anything else is `start_unknown` at its line, as a
    /// move before the linear axes are set is.
    ///
    /// Returns whether this move sets an angle that was unknown before it: it may turn the
    /// joint from anywhere, even when its word equals the assumed 0, so the caller judges it
    /// as a rotation (at its lower end, D64).
    fn rotary_known(
        &self,
        st: &FileState,
        ev: &gcode::Event,
        cyl: &Cylinder,
        from: &Joints,
        to: &Joints,
        col: &mut Collector,
    ) -> bool {
        let joints = [
            (from.a.is_some(), st.rotary_set[0]),
            (from.b.is_some(), st.rotary_set[1]),
            (from.c.is_some(), st.rotary_set[2]),
        ];
        let unknown = joints
            .iter()
            .any(|&(on, set)| on && set.is_none_or(|i| st.index <= i));
        if !unknown {
            return false;
        }
        let setting = joints.iter().any(|&(on, set)| on && set == Some(st.index));
        let xy_still = from.xyz.x == to.xyz.x && from.xyz.y == to.xyz.y;
        let turns = from.a != to.a || from.b != to.b || from.c != to.c;
        let top = cyl.point.z + cyl.radius - self.tol.height_noise_mm;
        let up_along_z = xy_still && !turns && to.xyz.z >= top;
        let above = from.xyz.z >= top && to.xyz.z >= top;
        if up_along_z || above || (setting && xy_still) {
            return setting;
        }
        col.push(
            Finding::new(
                code::START_UNKNOWN,
                Severity::Block,
                "the rotary angle is unknown until the program commands it (a rotary joint may \
                 stand anywhere when a file starts): before its first rotary word only a move \
                 along Z to the clearance cylinder's top, or one at that height or above, can \
                 be verified",
            )
            .at_line(st.fi, ev.line, ev.column),
        );
        setting
    }

    /// The clearance cylinder's rules for one piece of a rapid (M6.6, D64): a rapid that turns a
    /// rotary joint, or comes over the part, keeps the whole tool on or beyond the cylinder,
    /// judged at its lower end, since its axes may move in any order. A rapid along the tool
    /// axis alone (an approach or a retract) is the standoff's. A piece wholly beyond the
    /// cylinder touches no stock (the stock lies within it), so it needs no stock sweep. A
    /// piece below it at a tool axis other than +Z is judged on the tri-dexel stock (M6.7).
    fn cylinder_rapid(
        &self,
        cyl: &Cylinder,
        tool: &ToolModel,
        s: &PoseSegment,
        out: &mut Vec<Finding>,
    ) -> CylinderRapid {
        // A rotating rapid is judged at the lower end of the whole move (D64), once.
        let (e0, e1) = match (self.rotating, self.move_ends) {
            (true, Some((a, b))) => (a, b),
            _ => (s.from, s.to),
        };
        let heights = (
            cyl.height(&e0),
            cyl.height(&e1),
            cyl.height(&s.from),
            cyl.height(&s.to),
        );
        // The pieces' heights only check their tool axes; the rule reads the move's ends.
        let (Some(h0), Some(h1), Some(_), Some(_)) = heights else {
            out.push(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                "a tool axis not perpendicular to the rotary axis: only such axes are judged \
                 against the clearance cylinder (architecture §12.1)",
            ));
            return CylinderRapid::Stop;
        };
        let low = h0.min(h1);
        let u0 = s.from.axis.get();
        let d = s.to.p - s.from.p;
        // Along the tool axis within the height noise (issue #160, the owner's option (a)): the
        // forward kinematics at an angle that is no multiple of 90° leaves about 1e-15 mm
        // across the axis on a move straight along it. A move whose part across the axis
        // exceeds `height_noise_mm` is no retract or approach, and stays judged as crossing.
        let along_axis_only = !self.rotating
            && s.from.axis == s.to.axis
            && (d - u0 * d.dot(u0)).length() <= self.tol.height_noise_mm;
        let r = tool.shape.radius().max(tool.shape.shank_radius());
        let over = self.rotating || cyl.crossed_by(s.from.p, s.to.p, u0, r);
        // The joint-space subdivision bound (`fk_subdivision_mm`) does not enter here. This
        // holds for one part-side rotary joint with the tool along machine Z, the only chain a
        // clearance cylinder is accepted with (`clearance_cylinder`); a tool-side or second
        // rotary joint breaks it, and the bound must then be added. Here the
        // height is invariant under the rotation (the tip and the tool axis turn together about
        // the cylinder's axis) and linear in the linear joints, which the controller
        // interpolates linearly, so its least value over the move is at the pieces' ends, which
        // the forward kinematics gives exactly at the programmed joint values. Adding the bound
        // would refuse a rotation at the tangent height itself, where linking indexes (M6.12).
        let limit = cyl.radius - self.tol.height_noise_mm;
        if over && !along_axis_only && low < limit {
            let p = if h0 <= h1 { e0.p } else { e1.p };
            let what = if self.rotating {
                "rapid turns a rotary joint"
            } else {
                "rapid across the part"
            };
            out.push(
                Finding::new(
                    code::RAPID_CLEARANCE,
                    Severity::Block,
                    format!(
                        "{what} with its tip {low} mm above the rotary axis along the tool axis, inside the clearance cylinder (safe_r {} mm)",
                        cyl.radius
                    ),
                )
                .point(p.x, p.y, p.z)
                .value(low)
                .limit(cyl.radius),
            );
            // A rapid across the part inside the cylinder is still judged against the stock,
            // as a rapid below a table's clearance plane is (#153): on the tri-dexel, or at +Z
            // on the heightmap. A turning one is judged at its lower end alone (D64).
            return if !self.rotating && (self.rotary.is_some() || plus_z(s)) {
                CylinderRapid::Inside
            } else {
                CylinderRapid::Stop
            };
        }
        if plus_z(s) {
            return CylinderRapid::PlusZ;
        }
        // Beyond is decided from the move's ends, as the rule above is: the pieces' forward
        // kinematics round, and the height is exact at the ends (see above).
        if low >= limit {
            return CylinderRapid::Beyond;
        }
        if self.rotary.is_some() {
            return CylinderRapid::PlusZ;
        }
        out.push(Finding::new(
            code::UNSUPPORTED_AXIS_MODE,
            Severity::Block,
            "a rapid inside the clearance cylinder at a tool axis other than +Z: the stock there \
             is judged on the tri-dexel stock (M6.7)",
        ));
        CylinderRapid::Stop
    }

    /// The workpiece-frame fixtures as `(index, min, max)` in the WCS (M6.8): they turn with
    /// the part.
    fn workpiece_fixtures(&self) -> Vec<(usize, Vec3, Vec3)> {
        self.obstacles
            .iter()
            .filter(|o| {
                self.input
                    .fixtures
                    .get(o.index)
                    .is_some_and(|f| f.frame == FixtureFrame::Workpiece)
            })
            .map(|o| (o.index, o.min, o.max))
            .collect()
    }

    /// Machine-frame fixtures and a rotary unit's body on a rotary setup (M6.8; architecture
    /// §12.1): they do not turn with the part, and in machine coordinates the tool stands along
    /// +Z with its tip at the joints' XYZ (the fixtures are shifted into that frame by the WCS
    /// origin, as on a table setup), so the vertical-column checks judge them exactly, a rotary
    /// rapid included, the rotation moving nothing there.
    fn machine_fixtures(
        &self,
        tool: &ToolModel,
        ja: &Joints,
        jb: &Joints,
        feed: bool,
        grow: f64,
        out: &mut Vec<Finding>,
    ) {
        let machine = |o: &&Obstacle| {
            self.input
                .fixtures
                .get(o.index)
                .is_some_and(|f| f.frame == FixtureFrame::Machine)
        };
        for o in self.obstacles.iter().filter(machine) {
            let hit = if feed {
                let down = Vec3::new(0.0, 0.0, grow);
                o.feed_contact(&column_of(tool, grow), ja.xyz - down, jb.xyz - down)
            } else {
                o.rapid_contact(&column_of(tool, 0.0), ja.xyz, jb.xyz)
            };
            if let Some(h) = hit {
                out.push(fixture_finding(o, &h, if feed { "feed" } else { "rapid" }));
            }
        }
        self.machine_fixtures_holder(tool, ja, jb, feed, grow, out);
    }

    /// The holder pieces (M6.9) against the machine-frame fixtures: the tool is +Z in machine
    /// coordinates, its tip the joints' XYZ, the pieces grown by `grow` for a feed
    /// ([`crate::holder::Frustum::grown`]); a feed sweeps the segment, a rapid the whole box its
    /// axes span (review of #605, B2).
    /// Exact, 0 mm.
    fn machine_fixtures_holder(
        &self,
        tool: &ToolModel,
        ja: &Joints,
        jb: &Joints,
        feed: bool,
        grow: f64,
        out: &mut Vec<Finding>,
    ) {
        let Some(rot) = &self.rotary else { return };
        let Some(pieces) = rot.checks.as_ref().and_then(|c| c.pieces.get(&tool.number)) else {
            return;
        };
        if rot
            .checks
            .as_ref()
            .is_none_or(|c| c.machine_solids.is_empty())
        {
            return;
        }
        let sections = self
            .input
            .tools
            .get(&tool.number)
            .map_or(0, |t| t.holder.len());
        let grow = if feed { grow } else { 0.0 };
        let (a, b) = (ja.xyz, jb.xyz);
        let corners: [Vec3; 8] = std::array::from_fn(|m| {
            Vec3::new(
                if m & 1 == 0 { a.x } else { b.x },
                if m & 2 == 0 { a.y } else { b.y },
                if m & 4 == 0 { a.z } else { b.z },
            )
        });
        let z = pathcraft_geom::UnitVec3::Z;
        // Only a feed sweeps a segment; a rapid sweeps the box (review of #605, N3).
        let seg = feed.then(|| PoseSegment {
            from: Pose::new(a, z),
            to: Pose::new(b, z),
        });
        for p in pieces
            .iter()
            .filter(|p| p.kind != crate::holder::Kind::Shank)
        {
            let p = p.grown(grow);
            let name = p.kind.name(sections);
            for (i, solid) in rot.checks.iter().flat_map(|c| &c.machine_solids) {
                let worst = match &seg {
                    Some(seg) => match solid.piece_contact(&p, seg, 0.0) {
                        Ok(g) => g,
                        Err(e) => {
                            // Never dropped (review of #605, N1); the other pieces and
                            // fixtures are still judged (review of #605's fixes, N2).
                            out.push(Finding::new(e.code, Severity::Block, e.message));
                            continue;
                        }
                    },
                    None => solid.piece_contact_box(&p, &corners, 0.0),
                };
                if let Some(g) = worst {
                    let fname = self.input.fixtures.get(*i).map_or("", |f| f.name.as_str());
                    out.push(
                        Finding::new(
                            code::FIXTURE_CONTACT,
                            Severity::Block,
                            format!(
                                "{} move: the {name} reaches {} mm into fixture {i} ({fname})",
                                if feed { "feed" } else { "rapid" },
                                g.depth
                            ),
                        )
                        .point(g.at.x, g.at.y, g.at.z)
                        .value(g.depth)
                        .limit(0.0)
                        .detail(name.clone()),
                    );
                }
            }
        }
    }

    /// The workpiece-frame fixtures against the tool moving from `a` to `b` at the axis `u`
    /// (M6.8): in the frame where `u` is +Z the cutter (radius up to the flutes) and above it the
    /// shank's column, without end, must not reach into any fixture box (0 mm, as on a table).
    #[allow(clippy::too_many_arguments)]
    fn workpiece_fixture_contact(
        &mut self,
        tool: &ToolModel,
        u: pathcraft_geom::UnitVec3,
        a: Vec3,
        b: Vec3,
        grow: f64,
        what: &str,
        out: &mut Vec<Finding>,
    ) {
        let boxes = self.workpiece_fixtures();
        if boxes.is_empty() {
            return;
        }
        let Some(ch) = self.rotary.as_mut().and_then(|r| r.checks.as_mut()) else {
            return;
        };
        let t = match ch.turned.get(u) {
            Ok(t) => t,
            Err(m) => {
                out.push(Finding::new(code::UNSUPPORTED, Severity::Block, m));
                return;
            }
        };
        let z = pathcraft_geom::UnitVec3::Z;
        let fl = tool.shape.flute_length();
        let cutter = CutterShape::Flat {
            radius: tool.shape.radius() + grow,
            flute_length: fl,
            shank_radius: tool.shape.radius() + grow,
        };
        let shank = CutterShape::Flat {
            radius: tool.shape.shank_radius() + grow,
            flute_length: 1e6,
            shank_radius: tool.shape.shank_radius() + grow,
        };
        let ua = u.get();
        let seg = |lift: f64| PoseSegment {
            from: Pose::new(t.turn.apply(a + ua * lift), z),
            to: Pose::new(t.turn.apply(b + ua * lift), z),
        };
        for (i, solid) in &t.fixtures {
            for (shape, s, part) in [
                (&cutter, seg(-grow), "cutter"),
                (&shank, seg(fl - grow), "shank"),
            ] {
                let hit = match solid.gouge(shape, &s, 0.0) {
                    Ok(h) => h,
                    // Not reached: the turned frame holds the tool along +Z. Never dropped.
                    Err(u) => {
                        out.push(Finding::new(u.code, Severity::Block, u.message));
                        continue;
                    }
                };
                if let Some(g) = hit {
                    let at = t.turn.back(g.at);
                    let name = self.input.fixtures.get(*i).map_or("", |f| f.name.as_str());
                    out.push(
                        Finding::new(
                            code::FIXTURE_CONTACT,
                            Severity::Block,
                            format!(
                                "{what} move: the {part} reaches {} mm into fixture {i} ({name})",
                                g.depth
                            ),
                        )
                        .point(at.x, at.y, at.z)
                        .value(g.depth)
                        .limit(0.0),
                    );
                }
            }
        }
    }

    /// The holder pieces (M6.21, [`crate::holder`]) of a feed move on a table setup, the tip
    /// from `a` to `b`, each piece grown by the arc chord tolerance `grow` on every side
    /// ([`crate::holder::Frustum::grown`]; lowering would drop a section's top, review of
    /// #608, B1): against the stock as it stands ([`Heightmap::probe_pieces`]), the part and
    /// every fixture, exactly.
    /// The shank keeps its own column check, so only the holder pieces are taken. A move whose
    /// lowest holder piece stays `height_noise_mm` above the stock's top reads no column. M6.9's
    /// values (the owner's): every contact blocks; stock more than `height_noise_mm` inside a
    /// piece, part more than `gouge_mm`, a fixture at all.
    fn holder_table(&self, tool: &ToolModel, a: Vec3, b: Vec3, grow: f64, out: &mut Vec<Finding>) {
        let Some(th) = &self.table_holder else { return };
        let Some(pieces) = th.pieces.get(&tool.number) else {
            return;
        };
        let sections = self
            .input
            .tools
            .get(&tool.number)
            .map_or(0, |t| t.holder.len());
        let holders: Vec<crate::holder::Frustum> = pieces
            .iter()
            .filter(|p| p.kind != crate::holder::Kind::Shank)
            .map(|p| p.grown(grow))
            .collect();
        let noise = self.tol.height_noise_mm;
        let low = a.z.min(b.z) + holders.iter().map(|p| p.z0).fold(f64::INFINITY, f64::min);
        if low + noise < th.stock_top
            && let Some(hm) = &self.hm
            && let Some((d, at, i)) = hm.probe_pieces(&holders, a, b, noise)
        {
            let name = holders
                .get(i)
                .map_or(String::new(), |p| p.kind.name(sections));
            out.push(
                Finding::new(
                    code::HOLDER_CONTACT,
                    Severity::Block,
                    format!("feed move: stock lies {d} mm inside the tool's {name}"),
                )
                .point(at.x, at.y, at.z)
                .value(d)
                .limit(noise)
                .detail(name),
            );
        }
        let names: Vec<&str> = self
            .input
            .fixtures
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        holder_solids(
            &holders,
            sections,
            &HolderSweep::Move(a, b, grow),
            self.exact.as_ref(),
            &th.fixtures,
            &|p: Vec3| p,
            ("exact", self.tol.gouge_mm, "feed"),
            &names,
            out,
        );
    }

    /// The holder pieces (M6.21) of a rapid on a table setup, the tip anywhere in the dog-leg
    /// box from `a` to `b`: against the stock over that box ([`Heightmap::probe_pieces_box`],
    /// conservative by the pieces' taper), and against the part and the fixtures exactly over
    /// the whole box ([`HolderSweep::Box`]; its edges alone miss a narrowing or gapped stack,
    /// review of #605, B2). Thresholds and severity as [`Run::holder_table`].
    fn holder_table_rapid(&self, tool: &ToolModel, a: Vec3, b: Vec3, out: &mut Vec<Finding>) {
        let Some(th) = &self.table_holder else { return };
        let Some(pieces) = th.pieces.get(&tool.number) else {
            return;
        };
        let sections = self
            .input
            .tools
            .get(&tool.number)
            .map_or(0, |t| t.holder.len());
        let holders: Vec<crate::holder::Frustum> = pieces
            .iter()
            .copied()
            .filter(|p| p.kind != crate::holder::Kind::Shank)
            .collect();
        let noise = self.tol.height_noise_mm;
        let (lo, hi) = (a.min(b), a.max(b));
        let low = lo.z + holders.iter().map(|p| p.z0).fold(f64::INFINITY, f64::min);
        if low + noise < th.stock_top
            && let Some(hm) = &self.hm
            && let Some((d, at, i)) = hm.probe_pieces_box(&holders, lo, hi, noise)
        {
            let name = holders
                .get(i)
                .map_or(String::new(), |p| p.kind.name(sections));
            out.push(
                Finding::new(
                    code::HOLDER_CONTACT,
                    Severity::Block,
                    format!(
                        "rapid: stock lies {d} mm inside the tool's {name} (swept conservatively over the dog-leg box)"
                    ),
                )
                .point(at.x, at.y, at.z)
                .value(d)
                .limit(noise)
                .detail(name),
            );
        }
        let corners: [Vec3; 8] = std::array::from_fn(|i| {
            Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            )
        });
        let names: Vec<&str> = self
            .input
            .fixtures
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        holder_solids(
            &holders,
            sections,
            &HolderSweep::Box(corners),
            self.exact.as_ref(),
            &th.fixtures,
            &|p: Vec3| p,
            ("exact", self.tol.gouge_mm, "rapid"),
            &names,
            out,
        );
    }

    /// The holder and shank pieces (M6.9, [`crate::holder`]) of a move at the fixed axis `u`
    /// from `a` to `b` on a rotary setup, against the stock as it stands (the holder pieces;
    /// the shank's column is swept with the cut), the part and the workpiece-frame fixtures
    /// (every piece, exactly, in the frame where `u` is +Z). The owner's decisions
    /// (M6.9): every contact blocks; stock more than `height_noise_mm` inside a piece, part
    /// more than `gouge_mm`, a fixture at all.
    #[allow(clippy::too_many_arguments)]
    fn holder_rotary(
        &mut self,
        tool: &ToolModel,
        u: pathcraft_geom::UnitVec3,
        a: Vec3,
        b: Vec3,
        grow: f64,
        what: &str,
        out: &mut Vec<Finding>,
    ) {
        let Some(rot) = &self.rotary else { return };
        let Some(pieces) = rot.checks.as_ref().and_then(|c| c.pieces.get(&tool.number)) else {
            return;
        };
        let sections = self
            .input
            .tools
            .get(&tool.number)
            .map_or(0, |t| t.holder.len());
        // Grown, not lowered: a section has a finite top (review of #608, B1).
        let pieces: Vec<crate::holder::Frustum> = pieces.iter().map(|p| p.grown(grow)).collect();
        let ua = u.get();
        let noise = self.tol.height_noise_mm;
        let holders: Vec<crate::holder::Frustum> = pieces
            .iter()
            .copied()
            .filter(|p| p.kind != crate::holder::Kind::Shank)
            .collect();
        if let Some((d, at, i)) = rot.tdx.probe_pieces(&holders, ua, a, b, noise) {
            let name = holders
                .get(i)
                .map_or(String::new(), |p| p.kind.name(sections));
            out.push(
                Finding::new(
                    code::HOLDER_CONTACT,
                    Severity::Block,
                    format!("{what} move: stock lies {d} mm inside the tool's {name}"),
                )
                .point(at.x, at.y, at.z)
                .value(d)
                .limit(noise)
                .detail(name),
            );
        }
        self.holder_exact(tool, u, HolderSweep::Move(a, b, grow), sections, what, out);
    }

    /// Every piece (M6.9) of a move at `u` against the part and the workpiece-frame fixtures,
    /// exactly, in the frame where `u` is +Z (part more than `gouge_mm` inside, a fixture at
    /// all): along the move, or over a rapid's whole box ([`HolderSweep`]). The shank's column
    /// meets the fixtures already (`workpiece_fixture_contact`, `workpiece_fixture_column`), so
    /// only the holder pieces are taken there. One finding per piece and solid.
    fn holder_exact(
        &mut self,
        tool: &ToolModel,
        u: pathcraft_geom::UnitVec3,
        sweep: HolderSweep,
        sections: usize,
        what: &str,
        out: &mut Vec<Finding>,
    ) {
        let grow = match sweep {
            HolderSweep::Move(_, _, g) => g,
            HolderSweep::Box(_) => 0.0,
        };
        let Some(rot) = &self.rotary else { return };
        let Some(pieces) = rot.checks.as_ref().and_then(|c| c.pieces.get(&tool.number)) else {
            return;
        };
        let pieces: Vec<crate::holder::Frustum> = pieces.iter().map(|p| p.grown(grow)).collect();
        let gouge_tol = self.tol.gouge_mm;
        let fixture_names: Vec<&str> = self
            .input
            .fixtures
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        let Some(ch) = self.rotary.as_mut().and_then(|r| r.checks.as_mut()) else {
            return;
        };
        let t = match ch.turned.get(u) {
            Ok(t) => t,
            Err(m) => {
                out.push(Finding::new(code::UNSUPPORTED, Severity::Block, m));
                return;
            }
        };
        // In the turned frame: the move, or the box's corners (a rigid turn keeps their order
        // along the sides).
        let turned = match sweep {
            HolderSweep::Move(a, b, g) => HolderSweep::Move(t.turn.apply(a), t.turn.apply(b), g),
            HolderSweep::Box(c) => HolderSweep::Box(c.map(|p| t.turn.apply(p))),
        };
        let back = |p: Vec3| t.turn.back(p);
        holder_solids(
            &pieces,
            sections,
            &turned,
            t.part.as_ref(),
            &t.fixtures,
            &back,
            ("exact, turned", gouge_tol, what),
            &fixture_names,
            out,
        );
    }

    /// The holder pieces (M6.9) of a rapid on a rotary setup: against the stock over the box
    /// its machine axes span (`corners`, in the order of their bits; [`TriDexel::probe_pieces_box`],
    /// conservative by the pieces' taper), and against the part and the workpiece-frame
    /// fixtures exactly over the whole box ([`HolderSweep::Box`]). Not along the box's edges
    /// only: on a stack that narrows upward or has a gap, a tip inside the box can bring a wide
    /// section to a height no edge carries it to (review of #605, B2). Thresholds and severity
    /// as [`Run::holder_rotary`].
    fn holder_rapid(
        &mut self,
        tool: &ToolModel,
        u: pathcraft_geom::UnitVec3,
        corners: &[Vec3; 8],
        out: &mut Vec<Finding>,
    ) {
        let Some(rot) = &self.rotary else { return };
        let Some(pieces) = rot.checks.as_ref().and_then(|c| c.pieces.get(&tool.number)) else {
            return;
        };
        let sections = self
            .input
            .tools
            .get(&tool.number)
            .map_or(0, |t| t.holder.len());
        let holders: Vec<crate::holder::Frustum> = pieces
            .iter()
            .copied()
            .filter(|p| p.kind != crate::holder::Kind::Shank)
            .collect();
        let noise = self.tol.height_noise_mm;
        if let Some((d, at, i)) = rot.tdx.probe_pieces_box(&holders, u.get(), corners, noise) {
            let name = holders
                .get(i)
                .map_or(String::new(), |p| p.kind.name(sections));
            out.push(
                Finding::new(
                    code::HOLDER_CONTACT,
                    Severity::Block,
                    format!(
                        "rapid: stock lies {d} mm inside the tool's {name} (swept conservatively over the box its axes span)"
                    ),
                )
                .point(at.x, at.y, at.z)
                .value(d)
                .limit(noise)
                .detail(name),
            );
        }
        self.holder_exact(tool, u, HolderSweep::Box(*corners), sections, "rapid", out);
    }

    /// A rapid's workpiece-frame fixtures on a rotary setup (review of #604, B1): in the frame
    /// where the tool axis is +Z, the tool's column over the whole footprint of the box the
    /// rapid spans in machine coordinates, from the box's lowest tip height up (the table's rapid
    /// sweep), against each fixture box turned there (`fixture::column_over_polytope`).
    fn workpiece_fixture_column(
        &mut self,
        tool: &ToolModel,
        u: pathcraft_geom::UnitVec3,
        corners: &[Vec3],
        out: &mut Vec<Finding>,
    ) {
        let boxes = self.workpiece_fixtures();
        if boxes.is_empty() {
            return;
        }
        let Some(ch) = self.rotary.as_mut().and_then(|r| r.checks.as_mut()) else {
            return;
        };
        let t = match ch.turned.get(u) {
            Ok(t) => t,
            Err(m) => {
                out.push(Finding::new(code::UNSUPPORTED, Severity::Block, m));
                return;
            }
        };
        let foot: Vec<Vec3> = corners.iter().map(|&c| t.turn.apply(c)).collect();
        let Some(low) = foot.iter().copied().min_by(|p, q| p.z.total_cmp(&q.z)) else {
            return;
        };
        let column = (
            tool.shape.radius(),
            tool.shape.flute_length(),
            tool.shape.shank_radius(),
        );
        for (i, min, max) in boxes {
            let body: Vec<Vec3> = (0..8usize)
                .map(|m| {
                    t.turn.apply(Vec3::new(
                        if m & 1 == 0 { min.x } else { max.x },
                        if m & 2 == 0 { min.y } else { max.y },
                        if m & 4 == 0 { min.z } else { max.z },
                    ))
                })
                .collect();
            if let Some(depth) = crate::fixture::column_over_polytope(&foot, low.z, column, &body) {
                let at = t.turn.back(low);
                let name = self.input.fixtures.get(i).map_or("", |f| f.name.as_str());
                out.push(
                    Finding::new(
                        code::FIXTURE_CONTACT,
                        Severity::Block,
                        format!(
                            "rapid move (swept conservatively over the box its axes span): the tool reaches {depth} mm into fixture {i} ({name}) across its axis"
                        ),
                    )
                    .point(at.x, at.y, at.z)
                    .value(depth)
                    .limit(0.0),
                );
            }
        }
    }

    /// A rapid's piece on a rotary setup at a fixed tool axis (M6.8, D68): the workpiece-frame
    /// fixtures against the tool's column over the box the move spans in machine coordinates
    /// ([`Run::workpiece_fixture_column`]), the stock over that box (`rapid_contact_frame`), and
    /// a descent along the tool axis held to the standoff, measured along the axis.
    fn rapid_rotary(&mut self, tool: &ToolModel, s: &PoseSegment, out: &mut Vec<Finding>) -> bool {
        if s.from.axis != s.to.axis {
            // Not reached: a rotating rapid's pieces each hold one axis. Never a silent pass.
            out.push(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                "a rapid piece whose tool axis turns: judged from M7.6",
            ));
            return true;
        }
        let u = s.from.axis;
        let ua = u.get();
        let (a, b) = (s.from.p, s.to.p);
        let frame = match self.move_joints.and_then(|(j, _)| self.linear_map(&j)) {
            Some(map) => [
                map(Vec3::new(1.0, 0.0, 0.0)),
                map(Vec3::new(0.0, 1.0, 0.0)),
                map(Vec3::new(0.0, 0.0, 1.0)),
            ],
            None => {
                out.push(Finding::new(
                    code::INVALID_INPUT,
                    Severity::Block,
                    "the machine's axes cannot be found at this pose",
                ));
                return true;
            }
        };
        // The box's corners.
        let c = [
            (b - a).dot(frame[0]),
            (b - a).dot(frame[1]),
            (b - a).dot(frame[2]),
        ];
        let corner = |m: usize| {
            let pick = |bit: usize, k: usize| {
                if m & bit == 0 {
                    0.0
                } else {
                    c.get(k).copied().unwrap_or(0.0)
                }
            };
            a + frame[0] * pick(1, 0) + frame[1] * pick(2, 1) + frame[2] * pick(4, 2)
        };
        // Workpiece-frame fixtures turn with the part: the tool's column over the whole box,
        // from its lowest tip height up, as on a table (review of #604, B1).
        let corners: [Vec3; 8] = std::array::from_fn(corner);
        self.workpiece_fixture_column(tool, u, &corners, out);
        if self.checks {
            self.holder_rapid(tool, u, &corners, out);
        }
        let noise = self.tol.height_noise_mm;
        let Some(rot) = &self.rotary else {
            return false;
        };
        match rot.tdx.rapid_contact_frame(&tool.shape, s, frame, noise) {
            Err(u) => {
                out.push(Finding::new(u.code, Severity::Block, u.message));
                return true;
            }
            Ok(rc) if rc.cells > self.tol.rapid_contact_cells => {
                let w = rc.worst.unwrap_or([b.x, b.y, 0.0]);
                out.push(
                    Finding::new(
                        code::RAPID_CONTACT,
                        Severity::Block,
                        format!(
                            "rapid touches stock on {} rays (swept conservatively over the box its axes span), up to {} mm deep along the tool axis",
                            rc.cells, w[2]
                        ),
                    )
                    .point(w[0], w[1], a.z.min(b.z))
                    .value(w[2])
                    .limit(0.0),
                );
            }
            Ok(_) => {}
        }
        // A descent along the tool axis stops the standoff short of the stock: the stock may
        // not reach above the end lowered by the standoff. Along the axis within the height
        // noise, as `cylinder_rapid` reads it (#160), so every descent it lets through as an
        // approach keeps the standoff check.
        let d = b - a;
        let along = (d - ua * d.dot(ua)).length() <= self.tol.height_noise_mm && d.dot(ua) < 0.0;
        if along {
            let stand = self.tol.rapid_standoff_mm;
            let low = b - ua * (stand - noise);
            let probe = PoseSegment {
                from: Pose::new(low, u),
                to: Pose::new(low, u),
            };
            if let Ok(rc) = rot.tdx.rapid_contact_frame(&tool.shape, &probe, frame, 0.0)
                && let Some(w) = rc.worst
            {
                let gap = stand - noise - w[2];
                out.push(
                    Finding::new(
                        code::RAPID_CLEARANCE,
                        Severity::Block,
                        format!(
                            "rapid descent stops {gap} mm above the stock along the tool axis, less than {stand} mm"
                        ),
                    )
                    .point(b.x, b.y, b.z)
                    .value(gap)
                    .limit(stand),
                );
            }
        }
        false
    }

    /// A feed move's piece on a rotary setup at a fixed tool axis (M6.8, D68): the workpiece-
    /// frame fixtures and the exact part check in the frame where the tool axis is +Z
    /// ([`crate::turned`]), the cut on the tri-dexel stock, and the spindle, shank and ramp
    /// checks measured along the tool axis. Thread mills and cone cutters are refused at the
    /// start (`Run::new_with`).
    fn feed_rotary(
        &mut self,
        st: &mut FileState,
        tool: &ToolModel,
        s: &PoseSegment,
        grow: f64,
        descent: Option<f64>,
        out: &mut Vec<Finding>,
    ) -> bool {
        if s.from.axis != s.to.axis {
            out.push(Finding::new(
                code::UNSUPPORTED_AXIS_MODE,
                Severity::Block,
                "a tool axis that turns during a feed move (roadmap M7)",
            ));
            return true;
        }
        let u = s.from.axis;
        let ua = u.get();
        let (a, b) = (s.from.p, s.to.p);
        if self.checks {
            self.workpiece_fixture_contact(tool, u, a, b, grow, "feed", out);
            self.holder_rotary(tool, u, a, b, grow, "feed", out);
        }
        if tool.thread {
            return false;
        }
        // The exact part check, turned. A check never decides whether the move cuts: what it
        // cannot judge is its own finding, and the cut below runs as in a snapshot run.
        if self.exact.is_some()
            && let Some(ch) = self.rotary.as_mut().and_then(|r| r.checks.as_mut())
        {
            let shape = tool.shape.grown(grow);
            let gouge_tol = self.tol.gouge_mm;
            match ch.turned.get(u) {
                Err(m) => out.push(Finding::new(code::UNSUPPORTED, Severity::Block, m)),
                Ok(t) => {
                    // `exact` is set exactly when the part is closed, and the cache was built with the
                    // part then: every frame holds it.
                    debug_assert!(t.part.is_some());
                    if let Some(ex) = &t.part {
                        let z = pathcraft_geom::UnitVec3::Z;
                        let low = |p: Vec3| t.turn.apply(p - ua * grow);
                        let seg = PoseSegment {
                            from: Pose::new(low(a), z),
                            to: Pose::new(low(b), z),
                        };
                        match ex.gouge(&shape, &seg, gouge_tol) {
                            Ok(Some(g)) => {
                                let at = t.turn.back(g.at) + ua * grow;
                                out.push(
                                    Finding::new(
                                        code::GOUGE,
                                        Severity::Block,
                                        format!(
                                            "the cutter reaches {} mm into the part ({})",
                                            g.depth,
                                            if g.inside {
                                                "tip inside the solid"
                                            } else {
                                                "surface inside the cutter"
                                            }
                                        ),
                                    )
                                    .point(at.x, at.y, at.z)
                                    .value(g.depth)
                                    .limit(gouge_tol)
                                    .detail("exact, turned"),
                                );
                            }
                            Ok(None) => {}
                            Err(e) => out.push(Finding::new(e.code, Severity::Block, e.message)),
                        }
                    }
                }
            }
        }
        let Some(rot) = &mut self.rotary else {
            return false;
        };
        let c = match rot.cut(&tool.shape, s, grow) {
            Ok(c) => c,
            Err(e) => {
                out.push(Finding::new(e.code, Severity::Block, e.message));
                return true;
            }
        };
        st.removed += c.contact.removed_volume;
        self.changed = union_rect(self.changed, c.changed);
        if c.contact.cells > 0 && !st.spindle_on {
            let p = c.deepest.unwrap_or([b.x, b.y, b.z]);
            out.push(
                Finding::new(
                    code::SPINDLE_OFF_CUT,
                    Severity::Block,
                    format!(
                        "feed move removes material on {} rays with the spindle off",
                        c.contact.cells
                    ),
                )
                .point(p[0], p[1], p[2])
                .value(c.contact.max_depth),
            );
        }
        if let Some([x, y, excess]) = c.shank {
            out.push(
                Finding::new(
                    code::SHANK_CONTACT,
                    Severity::Block,
                    format!("stock reaches {excess} mm above the flutes into the shank, along the tool axis"),
                )
                .point(x, y, a.z.min(b.z))
                .value(excess)
                .limit(0.0),
            );
        }
        // The descent angle from the plane across the tool axis.
        let d = b - a;
        let down = -d.dot(ua);
        let angle = match descent {
            Some(x) => x,
            None if down > 0.0 => {
                let across = (d - ua * d.dot(ua)).length();
                if across == 0.0 {
                    90.0
                } else {
                    m::atan2(down, across) * (180.0 / m::PI)
                }
            }
            None => f64::NEG_INFINITY,
        };
        if angle > 0.0
            && let Some([x, y, z]) = c.below_start
            && angle > tool.max_ramp_deg
        {
            out.push(
                Finding::new(
                    code::RAMP_ANGLE,
                    Severity::Block,
                    format!(
                        "descends into material at {angle}° from the plane across the tool axis, steeper than the tool's {}°",
                        tool.max_ramp_deg
                    ),
                )
                .point(x, y, z)
                .value(angle)
                .limit(tool.max_ramp_deg),
            );
        }
        false
    }

    /// Rapid checks of one piece; `true` stops the move (a model that cannot represent it).
    fn rapid(&mut self, tool: &ToolModel, s: &PoseSegment, out: &mut Vec<Finding>) -> bool {
        let (a, b) = (s.from.p, s.to.p);
        if let Some(cyl) = self.cylinder {
            match self.cylinder_rapid(&cyl, tool, s, out) {
                CylinderRapid::Stop => return true,
                // Beyond the cylinder the tool touches no stock, part or workpiece-frame
                // fixture (all lie within it), but a machine-frame fixture, such as the rotary
                // unit's body, may stand anywhere. On the tri-dexel run `machine_fixtures`
                // judges those on the joints of every piece (M6.8). Otherwise, with the tool
                // along +Z they are checked here as on the table; at a turned tool axis they are
                // not verified.
                CylinderRapid::Beyond if self.rotary.is_some() => return false,
                CylinderRapid::Beyond => {
                    let machine = self.obstacles.iter().any(|o| {
                        self.input
                            .fixtures
                            .get(o.index)
                            .is_some_and(|f| f.frame == FixtureFrame::Machine)
                    });
                    if plus_z(s) {
                        let column = column_of(tool, 0.0);
                        for o in &self.obstacles {
                            if let Some(h) = o.rapid_contact(&column, a, b) {
                                out.push(fixture_finding(o, &h, "rapid"));
                            }
                        }
                    } else if machine {
                        out.push(Finding::new(
                            code::UNSUPPORTED_AXIS_MODE,
                            Severity::Block,
                            "a rapid at a tool axis other than +Z beside a machine-frame fixture \
                             or the rotary unit's body, without the tri-dexel stock that judges \
                             them",
                        ));
                        return true;
                    }
                    return false;
                }
                CylinderRapid::PlusZ | CylinderRapid::Inside => {}
            }
            if self.rotary.is_some() {
                if !self.checks {
                    // Rapids never change the stock: a snapshot run sweeps none (review of
                    // #609, N2).
                    return false;
                }
                return self.rapid_rotary(tool, s, out);
            }
        }
        // A keep-down rapid (M2h.15) keeps its clearance from the stock in every direction: the
        // cutter grown by it and lowered by it, the construction of the arc chords
        // (`CutterShape::grown`), swept as any rapid. A rapid straight up moves away from the
        // stock and is swept as a retract rapid: it starts where the cut left the tool.
        let up = a.x == b.x && a.y == b.y && b.z > a.z;
        let keep_down = self.keep_down.filter(|_| !up);
        // Fixtures keep the same clearance (D121, Q1 (a)): a low rapid past a clamp is checked
        // against the tool grown by `c` and lowered by it, not at 0 mm.
        let c = keep_down.unwrap_or(0.0);
        let column = column_of(tool, c);
        let lower = Vec3::new(0.0, 0.0, c);
        for o in &self.obstacles {
            if let Some(h) = o.rapid_contact(&column, a - lower, b - lower) {
                out.push(match keep_down {
                    None => fixture_finding(o, &h, "rapid"),
                    Some(c) => Finding::new(
                        code::FIXTURE_CONTACT,
                        Severity::Block,
                        format!(
                            "keep-down rapid: the {} grown by its clearance {c} mm reaches {} mm below the top of fixture {} ({}), measured vertically",
                            if h.shank { "shank" } else { "cutter" },
                            h.depth,
                            o.index,
                            o.name
                        ),
                    )
                    .point(h.at.x, h.at.y, h.at.z + c)
                    .value(h.depth)
                    .limit(0.0),
                });
            }
        }
        if !self.checks {
            return false; // rapids never change the stock
        }
        if plus_z(s) {
            self.holder_table_rapid(tool, a, b, out);
        }
        let Some(hm) = &self.hm else { return false };
        // A rapid along the tool axis sweeps the cutter's own profile (owner decision, issue
        // #13); a keep-down rapid keeps the grown cylinder, its clearance in every direction.
        let (shape, swept, sweep) = match keep_down {
            Some(c) => {
                let down = Vec3::new(0.0, 0.0, c);
                (
                    tool.shape.grown(c),
                    PoseSegment {
                        from: Pose::new(s.from.p - down, s.from.axis),
                        to: Pose::new(s.to.p - down, s.to.axis),
                    },
                    RapidSweep::Cylinder,
                )
            }
            None => (tool.shape, *s, RapidSweep::ProfileAlongAxis),
        };
        let rc = hm.rapid_contact(&shape, &swept, sweep, self.tol.height_noise_mm);
        if let (Some(t), Ok(r)) = (&mut self.tri, &rc) {
            t.rapid(&shape, &swept, sweep, self.tol.height_noise_mm, r);
        }
        match rc {
            Err(u) => {
                out.push(Finding::new(u.code, Severity::Block, u.message));
                return true;
            }
            Ok(rc) if rc.cells > self.tol.rapid_contact_cells => {
                let w = rc.worst.unwrap_or([s.to.p.x, s.to.p.y, 0.0]);
                let low = s.from.p.z.min(s.to.p.z);
                let f = match keep_down {
                    None => Finding::new(
                        code::RAPID_CONTACT,
                        Severity::Block,
                        format!(
                            "rapid touches stock in {} cells (swept conservatively over the dog-leg box), up to {} mm deep",
                            rc.cells, w[2]
                        ),
                    )
                    .value(w[2])
                    .limit(0.0),
                    // The depth into the grown tool, measured vertically (the heightmap's
                    // measure): the stock is within `c - depth` of the rapid's tool vertically,
                    // and no farther than that in any direction.
                    Some(c) => Finding::new(
                        code::RAPID_CONTACT,
                        Severity::Block,
                        format!(
                            "keep-down rapid comes within {} mm of the stock, measured vertically, in {} cells (swept conservatively over the dog-leg box), less than its clearance {c} mm",
                            (c - w[2]).max(0.0),
                            rc.cells
                        ),
                    )
                    .value((c - w[2]).max(0.0))
                    .limit(c),
                };
                out.push(f.point(w[0], w[1], low));
            }
            Ok(_) => {}
        }
        let r = tool.shape.radius();
        if a.x == b.x && a.y == b.y {
            if b.z < a.z
                && let Some(top) = hm.max_under(b.x, b.y, r)
                && b.z < top + self.tol.rapid_standoff_mm - self.tol.height_noise_mm
            {
                out.push(
                    Finding::new(
                        code::RAPID_CLEARANCE,
                        Severity::Block,
                        format!(
                            "rapid descent stops {} mm above the stock, less than {} mm",
                            b.z - top,
                            self.tol.rapid_standoff_mm
                        ),
                    )
                    .point(b.x, b.y, b.z)
                    .value(b.z - top)
                    .limit(self.tol.rapid_standoff_mm),
                );
            }
        } else if let (Some(cz), None) = (self.clearance_z, self.keep_down) {
            // Under keep-down rapids a rapid may travel below the plane: the sweep above holds
            // it to its clearance from the stock instead.
            let (x0, x1, y0, y1) = self.work;
            let over = a.x.min(b.x) - r <= x1
                && a.x.max(b.x) + r >= x0
                && a.y.min(b.y) - r <= y1
                && a.y.max(b.y) + r >= y0;
            let low = a.z.min(b.z);
            if over && low < cz {
                out.push(
                    Finding::new(
                        code::RAPID_CLEARANCE,
                        Severity::Block,
                        format!(
                            "rapid across the work at z = {low}, below the clearance plane z = {cz}"
                        ),
                    )
                    .point(b.x, b.y, low)
                    .value(low)
                    .limit(cz),
                );
            }
        }
        false
    }

    /// Feed checks of one piece. `grow` (mm) is the arc chord tolerance: the exact part,
    /// fixture and shank checks widen and lower the cutter by it, so that the chord stands for
    /// every point of its arc. `descent` is the steepest descent angle of the piece's stretch of
    /// arc (lines: from the piece itself). `true` stops the move.
    #[allow(clippy::too_many_arguments)]
    fn feed(
        &mut self,
        st: &mut FileState,
        tool: &ToolModel,
        s: &PoseSegment,
        tag: u32,
        grow: f64,
        descent: Option<f64>,
        out: &mut Vec<Finding>,
    ) -> bool {
        if self.rotary.is_some() {
            return self.feed_rotary(st, tool, s, grow, descent, out);
        }
        let down = Vec3::new(0.0, 0.0, grow);
        let lowered = PoseSegment {
            from: Pose::new(s.from.p - down, s.from.axis),
            to: Pose::new(s.to.p - down, s.to.axis),
        };
        let column = column_of(tool, grow);
        let obstacles: &[Obstacle] = if self.checks { &self.obstacles } else { &[] };
        for o in obstacles {
            if let Some(h) = o.feed_contact(&column, lowered.from.p, lowered.to.p) {
                out.push(fixture_finding(o, &h, "feed"));
            }
        }
        // The holder stack (M6.21), against the stock before this move cuts. A tool axis other
        // than +Z is the cut's `unsupported_axis_mode` (rule 7): the stack is judged about +Z only.
        if plus_z(s) {
            self.holder_table(tool, s.from.p, s.to.p, grow, out);
        }
        // A thread mill's cut, its neck and shank and its spindle are the thread region's
        // (oracle.md §2c); the heightmap keeps the stock as it was, at or above the true top.
        if tool.thread {
            return false;
        }
        // A snapshot run has no exact part. The exact check fails only where `cut` below fails
        // too (a tool axis other than +Z), so skipping it never changes which moves cut.
        if let Some(ex) = &self.exact {
            let shape = tool.shape.grown(grow);
            match ex.gouge(&shape, &lowered, self.tol.gouge_mm) {
                Ok(Some(g)) => out.push(
                    Finding::new(
                        code::GOUGE,
                        Severity::Block,
                        format!(
                            "the cutter reaches {} mm into the part ({})",
                            g.depth,
                            if g.inside {
                                "tip inside the solid"
                            } else {
                                "surface inside the cutter"
                            }
                        ),
                    )
                    .point(g.at.x, g.at.y, g.at.z + grow)
                    .value(g.depth)
                    .limit(self.tol.gouge_mm)
                    .detail("exact"),
                ),
                Ok(None) => {}
                Err(u) => {
                    out.push(Finding::new(u.code, Severity::Block, u.message));
                    return true;
                }
            }
        }
        let Some(hm) = &mut self.hm else {
            return false;
        };
        // The engagement is read off the stock before the piece cuts it (step 3c).
        let mut engaged = None;
        if let Some(meter) = &mut self.meter {
            let noise = self.tol.height_noise_mm;
            match meter.before_piece(hm, &tool.shape, s.from.p, s.to.p, noise, &self.cancel) {
                Ok(e) => engaged = e,
                Err(PieceError::Cancelled) => {
                    self.stopped = true;
                    return true;
                }
                Err(PieceError::Unsupported(u)) => {
                    out.push(Finding::new(u.code, Severity::Block, u.message));
                }
            }
        }
        let c = match hm.cut(&tool.shape, s, tag, grow) {
            Ok(c) => c,
            Err(u) => {
                out.push(Finding::new(u.code, Severity::Block, u.message));
                return true;
            }
        };
        if let Some(t) = &mut self.tri {
            t.feed(&tool.shape, s, grow, &c);
        }
        st.removed += c.contact.removed_volume;
        self.changed = union_rect(self.changed, c.changed);
        if let Some(fine) = &mut self.fine {
            fine.record(&tool.shape, s.from.p, s.to.p, tag);
        }
        if let Some(region) = &mut self.region {
            region.record_convex(&tool.shape, s.from.p, s.to.p, tag);
        }
        if c.contact.cells > 0
            && let (Some(meter), Some(e)) = (&mut self.meter, &engaged)
        {
            meter.record(e);
        }
        if c.contact.cells > 0 && !st.spindle_on {
            let p = c.deepest.unwrap_or([s.to.p.x, s.to.p.y, s.to.p.z]);
            out.push(
                Finding::new(
                    code::SPINDLE_OFF_CUT,
                    Severity::Block,
                    format!(
                        "feed move removes material in {} cells with the spindle off",
                        c.contact.cells
                    ),
                )
                .point(p[0], p[1], p[2])
                .value(c.contact.max_depth),
            );
        }
        if let Some([x, y, excess]) = c.shank {
            out.push(
                Finding::new(
                    code::SHANK_CONTACT,
                    Severity::Block,
                    format!("stock reaches {excess} mm above the flutes into the shank"),
                )
                .point(x, y, s.from.p.z.min(s.to.p.z) + tool.shape.flute_length())
                .value(excess)
                .limit(0.0),
            );
        }
        let (a, b) = (s.from.p, s.to.p);
        let angle = match descent {
            Some(d) => d,
            None if b.z < a.z => {
                let horiz = ((b.x - a.x) * (b.x - a.x) + (b.y - a.y) * (b.y - a.y)).sqrt();
                if horiz == 0.0 {
                    90.0
                } else {
                    m::atan2(a.z - b.z, horiz) * (180.0 / m::PI)
                }
            }
            None => f64::NEG_INFINITY,
        };
        if angle > 0.0
            && let Some([x, y, z]) = c.below_start
            && angle > tool.max_ramp_deg
        {
            out.push(
                Finding::new(
                    code::RAMP_ANGLE,
                    Severity::Block,
                    format!(
                        "descends into material at {angle}°, steeper than the tool's {}°",
                        tool.max_ramp_deg
                    ),
                )
                .point(x, y, z)
                .value(angle)
                .limit(tool.max_ramp_deg),
            );
        }
        false
    }

    /// Step 4 on a rotary setup's tri-dexel rays (M6.8, D68; `crate::ray_judge`): gouge,
    /// leftover and coverage, per face of the part. There is no achievable surface on this path
    /// (an open item): leftover is judged against part + allowance alone, so material a cutter
    /// cannot reach in an inside corner is reported as leftover, a warning, never hidden.
    fn compare_rotary(&self, rot: &RotaryRun, col: &mut Collector, met: &mut Metrics) {
        met.cell_mm = rot.tdx.grid.cell;
        met.cell_coarsened = rot.tdx.coarsened;
        met.grid_cells = rot.tdx.rays() as u64;
        met.removed_volume_mm3 = rot.removed;
        met.tri_dexel = true;
        met.achievable_surface = false;
        let e = &self.input.expect;
        // Target faces (M2h.13) are judged on the heightmap's cells only: on the rays the mask
        // would go unread, so it is refused rather than dropped (golden rule 2).
        if e.target_triangles.is_some() {
            col.push(Finding::new(
                code::UNSUPPORTED,
                Severity::Block,
                "target faces (`expect.target_triangles`) are not judged on a rotary setup's \
                 tri-dexel stock: leftover there is judged on the whole part"
                    .to_owned(),
            ));
        }
        // An open part has no inside: `part_not_closed` has blocked already.
        let Some(ex) = &self.exact else { return };
        let faces = crate::ray_judge::Faces::new(&self.input.part, e.faces.as_deref());
        let lim = crate::ray_judge::Limits {
            gouge: self.tol.gouge_mm,
            slack: e.scallop_max + self.tol.leftover_mm,
            // The smaller of the two: the distance is taken in three dimensions, so the rays
            // cannot tell a wall from a floor, and the larger would hide a floor's leftover under
            // a wall's allowance. It can only over-report (D122).
            allowance: e.allowance_xy.min(e.allowance_z),
        };
        let j = crate::ray_judge::judge(&rot.tdx, &self.input.stock, ex.bvh(), faces.as_ref(), lim);
        if let Some((d, p)) = j.gouge {
            met.max_gouge_mm = met.max_gouge_mm.max(d);
            col.push(
                Finding::new(
                    code::GOUGE,
                    Severity::Block,
                    format!(
                        "the final stock lies {d} mm inside the part on {} rays",
                        j.gouged_rays
                    ),
                )
                .point(p.x, p.y, p.z)
                .value(d)
                .limit(self.tol.gouge_mm)
                .detail(if j.gouge_bound {
                    "tri-dexel, upper bound: the search ran out of evaluations".to_owned()
                } else {
                    // The search refines a value past the limit to a quarter of it: the true
                    // depth is up to that much deeper (re-review of #604).
                    format!(
                        "tri-dexel, a lower bound: the true depth is at most {} mm deeper",
                        self.tol.gouge_mm / 4.0
                    )
                }),
            );
        }
        let (mut samples, mut covered) = (0u64, 0u64);
        let mut scallop = 0.0f64;
        for (&face, t) in &j.faces {
            samples += t.samples;
            covered += t.covered;
            scallop = scallop.max(t.scallop);
            if faces.is_some() {
                met.coverage_by_face.push(crate::report::FaceCoverage {
                    face,
                    coverage_pct: (t.samples > 0)
                        .then(|| 100.0 * t.covered as f64 / t.samples as f64),
                    samples: t.samples,
                });
            }
            if let Some((excess, p)) = t.worst {
                met.max_leftover_mm = met.max_leftover_mm.max(excess);
                let on = if faces.is_some() {
                    format!(" on face {face}")
                } else {
                    String::new()
                };
                col.push(
                    Finding::new(
                        code::UNEXPECTED_LEFTOVER,
                        Severity::Warn,
                        format!(
                            "unexpected leftover{on}: {} stretches along the rays, up to {excess} mm above the target ({} surface samples)",
                            t.leftover, t.samples
                        ),
                    )
                    .point(p.x, p.y, p.z)
                    .value(excess)
                    .detail(if t.worst_bound {
                        format!(
                            "rays={}, upper bound: the search ran out of evaluations",
                            t.leftover
                        )
                    } else {
                        format!(
                            "rays={}, a lower bound: the true excess is at most {} mm larger",
                            t.leftover,
                            lim.slack / 4.0
                        )
                    }),
                );
            }
        }
        // Every face of the part is listed; one no ray sampled has no coverage (review of #604).
        if let Some(ids) = e.faces.as_deref() {
            let listed: std::collections::BTreeSet<u32> =
                met.coverage_by_face.iter().map(|f| f.face).collect();
            let all: std::collections::BTreeSet<u32> = ids.iter().copied().collect();
            for face in all.difference(&listed) {
                met.coverage_by_face.push(crate::report::FaceCoverage {
                    face: *face,
                    coverage_pct: None,
                    samples: 0,
                });
            }
            met.coverage_by_face.sort_by_key(|f| f.face);
        }
        met.coverage_pct = if samples > 0 {
            100.0 * covered as f64 / samples as f64
        } else {
            100.0
        };
        if self
            .tools
            .values()
            .any(|t| matches!(t.shape, CutterShape::Ball { .. } | CutterShape::Bull { .. }))
        {
            met.scallop_mm = Some(scallop);
        }
    }

    /// Step 4: final stock against part + allowance and the achievable surface; the metrics.
    /// `Err(Cancelled)` at a checkpoint that finds the token set.
    fn compare(&self, col: &mut Collector, profile_work: u64) -> Result<Metrics, Cancelled> {
        let cancel = &self.cancel;
        let mut met = empty_metrics(self.input.resolution.cell);
        met.tol_gouge_mm = self.tol.gouge_mm;
        met.tol_leftover_mm = self.tol.leftover_mm;
        met.tessellation_tol_mm = self.input.tessellation_tol.filter(|t| t.is_finite());
        met.part_closed = self.part_closed;
        met.fk_subdivision_mm = self.fk_bound;
        if let Some(rot) = &self.rotary {
            self.compare_rotary(rot, col, &mut met);
            return Ok(met);
        }
        let Some(hm) = &self.hm else { return Ok(met) };
        let g = hm.grid;
        met.cell_mm = g.cell;
        met.cell_coarsened = hm.coarsened;
        met.grid_cells = g.cells() as u64;
        if self.had_arcs {
            met.sweep_error_mm = self.tol.arc_chord_cell_fraction * g.cell;
        }
        cancel.check()?;
        let (part_h, part_cos) = part_surface(&self.input.part, &g);
        cancel.check()?;
        let e = &self.input.expect;
        let bottom = hm.bottom();
        let slack = e.scallop_max + self.tol.leftover_mm;
        let ph_at = |i: usize, j: usize| -> f64 {
            part_h
                .get(j * g.nx + i)
                .map_or(f64::NEG_INFINITY, |&p| p as f64)
        };
        // Leftover is measured normal to the part's surface (D54): the height above the target
        // times cos θ of the facet under the cell, exact for a layer parallel to a plane. A cusp
        // of normal height h on a slope θ stands h / cos θ above the target, which no finite
        // stepover holds on a steep wall. Gouges and the safety checks keep the axial heights.
        let normal =
            |k: usize, above: f64| -> f64 { above * part_cos.get(k).map_or(1.0, |&c| c as f64) };
        // Dilation of the part's envelope by allowance_xy: the maximum of the part's height over
        // the disc of cells within the allowance. The plain loop below takes it per cell; the
        // disc filter of the achievable surface takes the same maximum for every cell at once
        // (on several cores, `par`), so its table is read where it exists. A maximum of the
        // same numbers is the same number in any order, except that of +0 and −0 the order
        // decides the sign: a part with a height of −0.0 keeps the plain loop.
        let allow_disc = achievable::allowance_disc(e.allowance_xy, g.cell);
        let mut dilation: Vec<f64> = Vec::new();
        if e.allowance_xy > 0.0 && !part_h.iter().any(|&p| p == 0.0 && p.is_sign_negative()) {
            let whole = achievable::Window {
                i0: 0,
                i1: g.nx,
                j0: 0,
                j1: g.ny,
            };
            let heights: Vec<f64> = (0..g.ny)
                .flat_map(|j| (0..g.nx).map(move |i| (i, j)))
                .map(|(i, j)| ph_at(i, j))
                .collect();
            cancel.check()?;
            dilation = achievable::disc_filter(
                &heights,
                whole,
                whole,
                &allow_disc,
                achievable::Op::Max,
                cancel,
            )?;
        }
        let dilated = |i: usize, j: usize| -> f64 {
            if i < g.nx
                && let Some(&d) = dilation.get(j * g.nx + i)
            {
                return d;
            }
            let mut best = f64::NEG_INFINITY;
            for &(dj, w) in &allow_disc {
                for di in -w..=w {
                    let (ii, jj) = (i as i64 + di, j as i64 + dj);
                    if ii < 0 || jj < 0 || ii >= g.nx as i64 || jj >= g.ny as i64 {
                        continue;
                    }
                    best = best.max(ph_at(ii as usize, jj as usize));
                }
            }
            best
        };
        // The target: part + allowance_z (the stock bottom where there is no part), raised to
        // the part dilated by allowance_xy where that is higher.
        let target = |i: usize, j: usize| -> f64 {
            let ph = ph_at(i, j);
            let t = if ph.is_finite() {
                ph + e.allowance_z
            } else {
                bottom
            };
            if e.allowance_xy > 0.0 {
                let d = dilated(i, j);
                if d.is_finite() {
                    return t.max(d + e.allowance_z);
                }
            }
            t
        };
        let area = g.cell * g.cell;
        let mut total = 0u64;
        let mut good = 0u64;
        let mut removed = 0.0f64;
        let mut gouges: BTreeMap<u32, (f64, [f64; 3])> = BTreeMap::new();
        // Cells above target + slack: (cell, gouged too); judged against the achievable
        // surface below.
        let mut high: Vec<(usize, bool)> = Vec::new();
        // Measured scallop: the highest stock above its target among the covered cells, normal
        // to the part's surface.
        let mut scallop = 0.0f64;
        /// What one cell contributes to the sums below: computed row by row on several cores
        /// ([`crate::par`]), added up afterwards in cell order.
        struct CellRec {
            /// Whether the cell holds stock at the start, and whether the model has it.
            counted: bool,
            modelled: bool,
            removed: f64,
            /// A gouge below the part: tag, depth, the stock's height.
            gouge: Option<(u32, f64, f64)>,
            /// Stock above the bottom, and its height above the target normal to the surface.
            above_bottom: bool,
            above_target: f64,
        }
        let cell_rec = |i: usize, j: usize| -> CellRec {
            let k = j * g.nx + i;
            let mut rec = CellRec {
                counted: false,
                modelled: false,
                removed: 0.0,
                gouge: None,
                above_bottom: false,
                above_target: 0.0,
            };
            // The thread region's columns judge its cells (oracle.md §2c item 5).
            if self
                .region
                .as_ref()
                .is_some_and(|r| r.contains(g.cx(i), g.cy(j)))
            {
                return rec;
            }
            let h0 = hm.initial(&self.input.stock, i, j);
            if h0 <= bottom {
                return rec;
            }
            rec.counted = true;
            let Some((h32, tag)) = hm.cell(i, j) else {
                return rec;
            };
            rec.modelled = true;
            let h = h32 as f64;
            rec.removed = h0 - h.max(bottom);
            let ph = ph_at(i, j);
            // A cell centre within tol.gouge of the part surface is not a gouge (the
            // definition in §2 step 3b): sub-micron overcuts at walls that do not run along
            // the grid would otherwise read as full-depth gouges (issue #13). The exact part
            // check judges walls.
            let near_surface = |ex: &ExactPart, h: f64| {
                let d = |z: f64| ex.bvh().distance(Vec3::new(g.cx(i), g.cy(j), z));
                d(h).max(d((h + ph) / 2.0)) <= self.tol.gouge_mm
            };
            if tag != 0
                && ph.is_finite()
                && h < ph - self.tol.gouge_mm
                && !self.exact.as_ref().is_some_and(|ex| near_surface(ex, h))
            {
                rec.gouge = Some((tag, ph - h, h));
            }
            // The floor of a hollow a necked cutter's flutes cut under the column's top (#41):
            // the column keeps its height, so the hollow is judged on its own, by the same rule.
            if let Some((f32_, ftag)) = hm.hollow(i, j) {
                let f = f64::from(f32_);
                if ftag != 0
                    && ph.is_finite()
                    && f < ph - self.tol.gouge_mm
                    && !self.exact.as_ref().is_some_and(|ex| near_surface(ex, f))
                    && rec.gouge.is_none_or(|(_, d, _)| ph - f > d)
                {
                    rec.gouge = Some((ftag, ph - f, f));
                }
            }
            rec.above_bottom = h > bottom;
            rec.above_target = normal(k, h - target(i, j));
            rec
        };
        let mut add = |i: usize, j: usize, rec: CellRec| {
            let k = j * g.nx + i;
            if !rec.counted {
                return;
            }
            total += 1;
            if !rec.modelled {
                return;
            }
            removed += rec.removed;
            let ok = rec.gouge.is_none();
            if let Some((tag, depth, h)) = rec.gouge {
                let entry = gouges.entry(tag).or_insert((0.0, [0.0; 3]));
                if depth > entry.0 {
                    *entry = (depth, [g.cx(i), g.cy(j), h]);
                }
                met.max_gouge_mm = met.max_gouge_mm.max(depth);
            }
            if rec.above_bottom && rec.above_target > slack {
                high.push((k, !ok));
                return;
            }
            if ok {
                good += 1;
                if rec.above_bottom {
                    scallop = scallop.max(rec.above_target);
                }
            }
        };
        if crate::par::threads() == 1 {
            // One thread: each cell is added as it is computed.
            for j in 0..g.ny {
                cancel.check()?;
                for i in 0..g.nx {
                    add(i, j, cell_rec(i, j));
                }
            }
        } else {
            let mut j0 = 0usize;
            while j0 < g.ny {
                let j1 = (j0 + ROWS_PER_HANDOVER).min(g.ny);
                let rows = crate::par::map(j1 - j0, 1, |r| {
                    (0..g.nx).map(|i| cell_rec(i, j0 + r)).collect::<Vec<_>>()
                });
                for (r, row) in rows.into_iter().enumerate() {
                    cancel.check()?;
                    for (i, rec) in row.into_iter().enumerate() {
                        add(i, j0 + r, rec);
                    }
                }
                j0 = j1;
            }
        }
        // Triangular tabs (step 4d, D150): stock the program cuts more than `tol.gouge` below
        // the material a declared triangular tab leaves is a gouge, per move, as below the
        // part. The tab's material lies between its base and its triangle, and no higher than
        // the stock stood at the start; a cell within `tol.gouge` of its surface across the
        // span is no gouge (`IgnoreRegion::tab_floor`), as a cell that near the part's is none.
        let mut tab_gouges: BTreeMap<u32, (f64, [f64; 3])> = BTreeMap::new();
        for r in &e.ignore_regions {
            let Some((base, _)) = r.triangle() else {
                continue;
            };
            for (k, surface, floor) in
                crate::hold::triangle_cells(&g, r, self.tol.gouge_mm, cancel)?
            {
                let (i, j) = (k % g.nx, k / g.nx);
                if self
                    .region
                    .as_ref()
                    .is_some_and(|t| t.contains(g.cx(i), g.cy(j)))
                {
                    continue;
                }
                let Some((h32, tag)) = hm.cell(i, j) else {
                    continue;
                };
                let h = f64::from(h32);
                let start = hm.initial(&self.input.stock, i, j);
                let depth = surface.min(start) - h.max(base);
                if tag != 0 && depth > self.tol.gouge_mm && h < floor {
                    let entry = tab_gouges.entry(tag).or_insert((0.0, [0.0; 3]));
                    if depth > entry.0 {
                        *entry = (depth, [g.cx(i), g.cy(j), h]);
                    }
                    met.max_gouge_mm = met.max_gouge_mm.max(depth);
                }
            }
        }
        // Scrap (step 4c, D162): stock a through-cut separates from the part is reported with
        // its area and leaves the coverage share; it is not judged against the achievable
        // surface. A gouged cell is never scrap (it lies over the part), and a cell a declared
        // region excuses stays that region's.
        if !high.is_empty() {
            let sc = crate::scrap::scrap(hm, &part_h, &e.ignore_regions, bottom, slack, cancel)?;
            if sc.components > 0 {
                // Per component: cells, the highest stock above its target and where.
                let mut parts: BTreeMap<u32, (u64, f64, usize)> = BTreeMap::new();
                let mut kept = Vec::with_capacity(high.len());
                for (n, &(k, gouged)) in high.iter().enumerate() {
                    if n % CHECK_EVERY == CHECK_EVERY - 1 {
                        cancel.check()?;
                    }
                    let (i, j) = (k % g.nx, k / g.nx);
                    let h = hm.cell(i, j).map_or(bottom, |c| f64::from(c.0));
                    // A region the job declares keeps its cells: ignored leftover, as declared.
                    let declared = || {
                        e.ignore_regions
                            .iter()
                            .any(|r| r.excuses(g.cx(i), g.cy(j), h, slack))
                    };
                    let Some(c) = sc.component(k).filter(|_| !gouged && !declared()) else {
                        kept.push((k, gouged));
                        continue;
                    };
                    let above = normal(k, h - target(i, j));
                    let entry = parts.entry(c).or_insert((0, f64::NEG_INFINITY, k));
                    entry.0 += 1;
                    if above > entry.1 {
                        entry.1 = above;
                        entry.2 = k;
                    }
                    total = total.saturating_sub(1);
                }
                high = kept;
                for (cells, above, k) in parts.into_values() {
                    let region_area = cells as f64 * area;
                    met.scrap_area_mm2 += region_area;
                    let (i, j) = (k % g.nx, k / g.nx);
                    let h = hm.cell(i, j).map_or(bottom, |c| f64::from(c.0));
                    col.push(
                        Finding::new(
                            code::SCRAP,
                            Severity::Metric,
                            format!(
                                "scrap: {region_area} mm² of stock a through-cut separates from \
                                 the part, up to {above} mm above the target"
                            ),
                        )
                        .point(g.cx(i), g.cy(j), h)
                        .value(region_area)
                        .detail(format!("area_mm2={region_area}")),
                    );
                }
            }
        }
        // The achievable surface (§2 step 4) of the program's tools over the cells that fail
        // against the target alone: flat cutters on their bounding window, others per cell
        // (branch and bound, under a work cap). A cell where some tool's surface is unknown gets
        // none and is judged against the target alone, which never excuses leftover.
        let shapes: Vec<CutterShape> = self
            .used_tools
            .iter()
            .filter_map(|t| self.tools.get(t))
            // A thread mill's stand-in cylinder is no cutter shape; its region is judged apart.
            .filter(|t| !t.thread)
            .map(|t| t.shape)
            .collect();
        met.achievable_surface = !shapes.is_empty();
        let mut ach: BTreeMap<usize, f64> = BTreeMap::new();
        if let (false, Some(i0), Some(i1), Some(j0), Some(j1)) = (
            shapes.is_empty(),
            high.iter().map(|&(k, _)| k % g.nx).min(),
            high.iter().map(|&(k, _)| k % g.nx).max(),
            high.first().map(|&(k, _)| k / g.nx),
            high.last().map(|&(k, _)| k / g.nx),
        ) {
            let win = achievable::Window {
                i0,
                i1: i1 + 1,
                j0,
                j1: j1 + 1,
            };
            let mut best: Vec<f64> = vec![f64::INFINITY; win.cells()];
            for s in shapes
                .iter()
                .filter(|s| matches!(s, CutterShape::Flat { .. }))
            {
                let a = achievable::closing_flat_cancellable(
                    &target,
                    g.nx,
                    g.ny,
                    g.cell,
                    s.radius(),
                    win,
                    cancel,
                )?;
                for (b, v) in best.iter_mut().zip(a) {
                    *b = b.min(v);
                }
            }
            let cells: Vec<(usize, usize)> =
                high.iter().map(|&(k, _)| (k % g.nx, k / g.nx)).collect();
            let mut known = vec![true; cells.len()];
            let mut work = profile_work;
            for s in shapes
                .iter()
                .filter(|s| !matches!(s, CutterShape::Flat { .. }))
            {
                let a = achievable::closing_profile_cancellable(
                    &target, g.nx, g.ny, g.cell, s, &cells, &mut work, cancel,
                )?;
                for (n, (&(i, j), v)) in cells.iter().zip(a).enumerate() {
                    let w = (j - win.j0) * win.width() + (i - win.i0);
                    match (v, best.get_mut(w)) {
                        (Some(v), Some(b)) => *b = b.min(v),
                        _ => {
                            if let Some(kn) = known.get_mut(n) {
                                *kn = false;
                            }
                        }
                    }
                }
            }
            for (n, &(k, _)) in high.iter().enumerate() {
                let (i, j) = (k % g.nx, k / g.nx);
                let w = (j - win.j0) * win.width() + (i - win.i0);
                if !known.get(n).copied().unwrap_or(false) {
                    met.achievable_skipped_cells += 1;
                    continue;
                }
                if let Some(&v) = best.get(w) {
                    ach.insert(k, v);
                }
            }
        }
        // Placements off the cell lattice (step 4, D167, D168): leftover the lattice's surface
        // excuses is reached when some placement of a program's tool within its radius fits
        // the part's mesh within tol.gouge at the cell's target. Without allowances only (the
        // part itself is then the target), and only where a cutter shrunk by half a cell's
        // diagonal on the lattice reaches the cell, which every such placement implies.
        if let Some(ex) = self.exact.as_ref()
            && e.allowance_xy == 0.0
            && e.allowance_z == 0.0
            && !ach.is_empty()
        {
            let excused = |k: usize, a: f64| -> bool {
                let (i, j) = (k % g.nx, k / g.nx);
                let h = hm.cell(i, j).map_or(bottom, |c| f64::from(c.0));
                normal(k, h - a.max(target(i, j))) <= slack
            };
            // A floor: the cell's eight neighbours have its target exactly. A floor left short
            // is the defect this reach finds; on a slope every cell has its own target, and a
            // search per cell would cost a run its time.
            let floor = |k: usize| -> bool {
                let (i, j) = (k % g.nx, k / g.nx);
                if i == 0 || j == 0 || i + 1 >= g.nx || j + 1 >= g.ny {
                    return false;
                }
                let t = target(i, j);
                (j - 1..=j + 1).all(|jj| (i - 1..=i + 1).all(|ii| target(ii, jj) == t))
            };
            let cands: Vec<usize> = high
                .iter()
                .map(|&(k, _)| k)
                .filter(|k| ach.get(k).is_some_and(|&a| excused(*k, a)) && floor(*k))
                .collect();
            let top = self
                .input
                .part
                .vertices()
                .iter()
                .map(|v| v.z)
                .fold(f64::NEG_INFINITY, f64::max);
            let mut budget = profile_work;
            if let (false, Some(i0), Some(i1), Some(j0), Some(j1)) = (
                cands.is_empty(),
                cands.iter().map(|&k| k % g.nx).min(),
                cands.iter().map(|&k| k % g.nx).max(),
                cands.iter().map(|&k| k / g.nx).min(),
                cands.iter().map(|&k| k / g.nx).max(),
            ) {
                let win = achievable::Window {
                    i0,
                    i1: i1 + 1,
                    j0,
                    j1: j1 + 1,
                };
                let hd = achievable::half_diagonal(g.cell);
                for s in &shapes {
                    // Flat end mills and cone cutters (drills among them), the tools that make
                    // holes and slots of their own size; a ball's or a bull-nose's reach keeps
                    // the lattice's surface, since searching their exact depth at every foot
                    // of a 3D part costs a run its time.
                    if matches!(s, CutterShape::Ball { .. } | CutterShape::Bull { .. }) {
                        continue;
                    }
                    let r = s.radius();
                    let gm = self.tol.gouge_mm;
                    if r <= hd + gm {
                        continue;
                    }
                    // Which cells may start a search: those a cutter shrunk by `h + tol.gouge`
                    // on the lattice reaches (a flat cutter: dilated over `R − h − tol.gouge`,
                    // eroded over `R + h`, which every placement that fits implies; another
                    // profile: its closing shrunk by `2h + tol.gouge`, a filter of the search's
                    // cost only). Every candidate takes the credit of every placement found.
                    let cells: Vec<(usize, usize)> =
                        cands.iter().map(|&k| (k % g.nx, k / g.nx)).collect();
                    let starts: Vec<bool> = if let CutterShape::Flat { .. } = s {
                        let shrunk = achievable::closing_flat_radii(
                            &target,
                            g.nx,
                            g.ny,
                            g.cell,
                            r - hd - gm,
                            r + hd,
                            win,
                            cancel,
                        )?;
                        cells
                            .iter()
                            .zip(&cands)
                            .map(|(&(i, j), &k)| {
                                j.checked_sub(win.j0)
                                    .zip(i.checked_sub(win.i0))
                                    .and_then(|(dj, di)| shrunk.get(dj * win.width() + di))
                                    .is_some_and(|&v| !excused(k, v))
                            })
                            .collect()
                    } else {
                        let e = 2.0 * hd + gm;
                        if r <= e {
                            continue;
                        }
                        let mut work = profile_work;
                        achievable::closing_profile_cancellable(
                            &target,
                            g.nx,
                            g.ny,
                            g.cell,
                            &s.grown(-e),
                            &cells,
                            &mut work,
                            cancel,
                        )?
                        .iter()
                        .zip(&cands)
                        .map(|(v, &k)| v.is_some_and(|v| !excused(k, v)))
                        .collect()
                    };
                    let fit = crate::reach::Fit::new(ex.bvh(), s, top, self.tol.gouge_mm);
                    // Placements found: (x, y, tip height, the radius credited about it), by
                    // squares of the cutter's radius, so a cell reads only those near it.
                    let mut found: BTreeMap<(i64, i64), Vec<[f64; 4]>> = BTreeMap::new();
                    let square =
                        |x: [f64; 2]| ((x[0] / r).floor() as i64, (x[1] / r).floor() as i64);
                    // Where searches ended without a fit, per tip height (its bits).
                    let mut dead: BTreeMap<u64, Vec<[f64; 2]>> = BTreeMap::new();
                    let reached =
                        |found: &BTreeMap<(i64, i64), Vec<[f64; 4]>>, x: [f64; 2]| -> f64 {
                            let (si, sj) = square(x);
                            (-1..=1)
                                .flat_map(|dj| (-1..=1).map(move |di| (si + di, sj + dj)))
                                .filter_map(|q| found.get(&q))
                                .flatten()
                                .filter_map(|p| {
                                    let rho = {
                                        let (dx, dy) = (p[0] - x[0], p[1] - x[1]);
                                        (dx * dx + dy * dy).sqrt()
                                    };
                                    (rho <= p[3])
                                        .then(|| crate::profile::height(s, rho))
                                        .flatten()
                                        .map(|up| p[2] + up)
                                })
                                .fold(f64::INFINITY, f64::min)
                        };
                    for ((&k, &(i, j)), &start) in cands.iter().zip(&cells).zip(&starts) {
                        let Some(&a) = ach.get(&k) else { continue };
                        let x = [g.cx(i), g.cy(j)];
                        if !start || budget == 0 || !excused(k, reached(&found, x).min(a)) {
                            continue;
                        }
                        let t = target(i, j);
                        let dead_here = dead.entry(t.to_bits()).or_default();
                        if let Some((p, rho)) = fit.place(x, t, dead_here, &mut budget, cancel)? {
                            found
                                .entry(square(p))
                                .or_default()
                                .push([p[0], p[1], t, rho]);
                        }
                    }
                    for (&k, &(i, j)) in cands.iter().zip(&cells) {
                        let Some(&a) = ach.get(&k) else { continue };
                        let v = reached(&found, [g.cx(i), g.cy(j)]);
                        if v < a {
                            ach.insert(k, v);
                        }
                    }
                }
            }
        }
        // The target faces (M2h.13): leftover nearer a face the job does not ask for is
        // `unselected_leftover`, a metric, and leaves the coverage share. Built only when
        // there is leftover to attribute; the input check has matched the mask to the part.
        let targets = match &e.target_triangles {
            Some(m) if !high.is_empty() && m.len() == self.input.part.triangle_count() => Some(
                crate::targets::Targets::new(&self.input.part, m, self.tol.gouge_mm),
            ),
            _ => None,
        };
        // Leftover mask: 0 none, 1 unexpected, 2 inside an ignore region; plus excess.
        let mut mask = vec![0u8; g.cells()];
        let mut excess = vec![0f32; g.cells()];
        cancel.check()?;
        for (n, &(k, gouged)) in high.iter().enumerate() {
            if n % CHECK_EVERY == CHECK_EVERY - 1 {
                cancel.check()?;
            }
            let (i, j) = (k % g.nx, k / g.nx);
            let Some((h32, _)) = hm.cell(i, j) else {
                continue;
            };
            let h = h32 as f64;
            let t = ach.get(&k).map_or(target(i, j), |&a| a.max(target(i, j)));
            if normal(k, h - t) <= slack {
                if !gouged {
                    good += 1;
                    scallop = scallop.max(normal(k, h - t));
                }
                continue;
            }
            // Leftover a declared region excuses is intended, not a miss: reported with its
            // area and its height above the target, and counted as covered. Above a region's
            // top, the excess of unexpected leftover is measured from that top.
            let (x, y) = (g.cx(i), g.cy(j));
            let ignored = e.ignore_regions.iter().any(|r| r.excuses(x, y, h, slack));
            if !ignored
                && targets
                    .as_ref()
                    .is_some_and(|tg| tg.excuses(Vec3::new(x, y, h)))
            {
                total = total.saturating_sub(1);
                met.unselected_leftover_area_mm2 += area;
                met.unselected_leftover_max_mm =
                    met.unselected_leftover_max_mm.max(normal(k, h - t));
                continue;
            }
            let t = if ignored {
                t
            } else {
                e.ignore_regions
                    .iter()
                    .filter(|r| r.contains(x, y))
                    .filter_map(|r| r.top)
                    .fold(t, f64::max)
            };
            if let Some(mk) = mask.get_mut(k) {
                *mk = if ignored { 2 } else { 1 };
            }
            if let Some(ex) = excess.get_mut(k) {
                *ex = (h - t) as f32;
            }
            if ignored {
                if !gouged {
                    good += 1;
                }
            } else {
                met.max_leftover_mm = met.max_leftover_mm.max(h - t);
            }
        }
        met.removed_volume_mm3 = removed * area;
        if shapes
            .iter()
            .any(|s| matches!(s, CutterShape::Ball { .. } | CutterShape::Bull { .. }))
        {
            met.scallop_mm = Some(scallop);
        }
        // The thread region (oracle.md §2c): its columns, gouges, leftover, neck and shank
        // contact and cutting with the spindle off. Coverage counts both grids by area.
        let (mut cov_total, mut cov_good) = (total as f64 * area, good as f64 * area);
        // Whether the thread region's columns count; without them the share is the main grid's
        // count ratio, computed as before so its last digit does not move.
        let mut by_area = false;
        if let (Some(region), Some(ex)) = (&self.region, &self.exact)
            && region.active()
        {
            let e = &self.input.expect;
            let r = region.judge(
                &self.input.stock,
                ex.bvh(),
                &self.threads,
                self.tol.gouge_mm,
                self.tol.leftover_mm,
                e.allowance_xy.max(e.allowance_z),
                self.tol.height_noise_mm,
                cancel,
            )?;
            let blame = |tag: u32| {
                self.moves
                    .get((tag as usize).wrapping_sub(1))
                    .copied()
                    .unwrap_or((0, 0, 0))
            };
            if let Some(why) = &r.unsupported {
                // Located at the move to blame where there is one (#539: rule 2's locations).
                let mut f = Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!("{why}: the thread region cannot be judged"),
                );
                if let Some(tag) = r.unsupported_tag {
                    let (fi, line, column) = blame(tag);
                    f = f.at_line(fi, line, column);
                }
                col.push(f);
            }
            let ra = r.cell * r.cell;
            cov_total += r.columns as f64 * ra;
            cov_good += r.good_columns as f64 * ra;
            by_area = r.columns > 0;
            met.removed_volume_mm3 += r.removed_mm3;
            met.sweep_error_mm = met.sweep_error_mm.max(r.sweep_error_mm);
            for (tag, (depth, p)) in &r.gouges {
                met.max_gouge_mm = met.max_gouge_mm.max(*depth);
                let (fi, line, column) = blame(*tag);
                col.push(
                    Finding::new(
                        code::GOUGE,
                        Severity::Block,
                        format!("the final stock lies {depth} mm inside the part"),
                    )
                    .at_line(fi, line, column)
                    .point(p[0], p[1], p[2])
                    .value(*depth)
                    .limit(self.tol.gouge_mm)
                    .detail(format!("thread region {} mm", r.cell)),
                );
            }
            // The exact check (§2c item 4) reports the moves whose gouge no ray met, except a
            // move that only continues the gouge of the move before it from their shared
            // endpoint (thread_exact.rs, "Reporting").
            for (tag, (depth, p)) in &r.exact_gouges {
                if r.gouges.contains_key(tag) || r.exact_continued.contains(tag) {
                    continue;
                }
                met.max_gouge_mm = met.max_gouge_mm.max(*depth);
                let (fi, line, column) = blame(*tag);
                col.push(
                    Finding::new(
                        code::GOUGE,
                        Severity::Block,
                        format!("the thread mill reaches {depth} mm past the part's surface"),
                    )
                    .at_line(fi, line, column)
                    .point(p[0], p[1], p[2])
                    .value(*depth)
                    .limit(self.tol.gouge_mm)
                    .detail("thread mill, exact check".to_string()),
                );
            }
            for (piece, map) in [("neck", &r.neck_gouges), ("shank", &r.shank_gouges)] {
                for (tag, (depth, p)) in map {
                    met.max_gouge_mm = met.max_gouge_mm.max(*depth);
                    let (fi, line, column) = blame(*tag);
                    col.push(
                        Finding::new(
                            code::GOUGE,
                            Severity::Block,
                            format!("the thread mill's {piece} reaches {depth} mm into the part"),
                        )
                        .at_line(fi, line, column)
                        .point(p[0], p[1], p[2])
                        .value(*depth)
                        .limit(self.tol.gouge_mm)
                        .detail(format!("thread region {} mm, {piece}", r.cell)),
                    );
                }
            }
            for (tag, (piece, ov, p)) in &r.contacts {
                let (fi, line, column) = blame(*tag);
                col.push(
                    Finding::new(
                        code::SHANK_CONTACT,
                        Severity::Block,
                        format!("stock meets the thread mill's {piece} over {ov} mm"),
                    )
                    .at_line(fi, line, column)
                    .point(p[0], p[1], p[2])
                    .value(*ov)
                    .limit(0.0)
                    .detail(*piece),
                );
            }
            for (tag, (ov, p)) in &r.spindle_off {
                let (fi, line, column) = blame(*tag);
                col.push(
                    Finding::new(
                        code::SPINDLE_OFF_CUT,
                        Severity::Block,
                        "a thread mill removes material with the spindle off",
                    )
                    .at_line(fi, line, column)
                    .point(p[0], p[1], p[2])
                    .value(*ov),
                );
            }
            for (tag, (angle, limit, p)) in &r.ramps {
                let (fi, line, column) = blame(*tag);
                col.push(
                    Finding::new(
                        code::RAMP_ANGLE,
                        Severity::Block,
                        format!(
                            "a thread mill descends into material at {angle}°, steeper than the tool's {limit}°"
                        ),
                    )
                    .at_line(fi, line, column)
                    .point(p[0], p[1], p[2])
                    .value(*angle)
                    .limit(*limit),
                );
            }
            if let Some((excess, p)) = r.leftover {
                met.max_leftover_mm = met.max_leftover_mm.max(excess);
                col.push(
                    Finding::new(
                        code::UNEXPECTED_LEFTOVER,
                        Severity::Warn,
                        format!(
                            "unexpected leftover in the thread region: {} mm², up to {excess} mm above the part",
                            r.leftover_area_mm2
                        ),
                    )
                    .point(p[0], p[1], p[2])
                    .value(excess)
                    .detail(format!("area_mm2={}", r.leftover_area_mm2)),
                );
            }
        }
        met.coverage_pct = if by_area && cov_total > 0.0 {
            100.0 * cov_good / cov_total
        } else if total > 0 {
            100.0 * good as f64 / total as f64
        } else {
            100.0
        };
        // The engraving region on its fine cells (oracle.md §3): gouges the main grid's cells
        // are too coarse to hold.
        let mut fine_gouges = BTreeMap::new();
        if let (Some(fine), Some(ex)) = (&self.fine, &self.exact)
            && fine.active()
        {
            let r = fine.judge(&self.input.stock, ex, self.tol.gouge_mm, cancel)?;
            match &r.skipped {
                Some(why) => col.push(
                    Finding::new(
                        code::GRID_COARSENED,
                        Severity::Warn,
                        format!(
                            "{why}; the engraving region is judged on the {} mm grid alone",
                            g.cell
                        ),
                    )
                    .value(g.cell)
                    .limit(r.cell),
                ),
                None => {
                    met.fine_cell_mm = Some(r.cell);
                    met.fine_cells = r.cells;
                }
            }
            for (depth, _) in r.gouges.values() {
                met.max_gouge_mm = met.max_gouge_mm.max(*depth);
            }
            fine_gouges = r.gouges;
        }
        let fine_cell = self.tol.cell_vbit_engraver_mm;
        for (tag, (depth, p), detail) in gouges
            .into_iter()
            .map(|(t, v)| (t, v, "heightmap".to_owned()))
            .chain(
                fine_gouges
                    .into_iter()
                    .map(|(t, v)| (t, v, format!("heightmap {fine_cell} mm"))),
            )
        {
            let (fi, line, column) = self
                .moves
                .get(tag as usize - 1)
                .copied()
                .unwrap_or((0, 0, 0));
            col.push(
                Finding::new(
                    code::GOUGE,
                    Severity::Block,
                    format!("the final stock lies {depth} mm below the part surface"),
                )
                .at_line(fi, line, column)
                .point(p[0], p[1], p[2])
                .value(depth)
                .limit(self.tol.gouge_mm)
                .detail(detail),
            );
        }
        for (tag, (depth, p)) in tab_gouges {
            let (fi, line, column) = tag
                .checked_sub(1)
                .and_then(|t| self.moves.get(t as usize))
                .copied()
                .unwrap_or((0, 0, 0));
            col.push(
                Finding::new(
                    code::GOUGE,
                    Severity::Block,
                    format!("the final stock lies {depth} mm below a triangular tab's material"),
                )
                .at_line(fi, line, column)
                .point(p[0], p[1], p[2])
                .value(depth)
                .limit(self.tol.gouge_mm)
                .detail("triangular tab".to_owned()),
            );
        }
        // Leftover regions: 4-connected components of the mask (iterative flood fill).
        let mut seen = vec![false; g.cells()];
        for start in 0..g.cells() {
            if start % CHECK_EVERY == CHECK_EVERY - 1 {
                cancel.check()?;
            }
            let kind = mask.get(start).copied().unwrap_or(0);
            if kind == 0 || seen.get(start).copied().unwrap_or(true) {
                continue;
            }
            let mut stack = vec![start];
            if let Some(s) = seen.get_mut(start) {
                *s = true;
            }
            let mut cells = 0u64;
            let mut worst = (f64::NEG_INFINITY, start);
            while let Some(k) = stack.pop() {
                cells += 1;
                let ex = excess.get(k).map_or(0.0, |&v| v as f64);
                if ex > worst.0 {
                    worst = (ex, k);
                }
                let (i, j) = (k % g.nx, k / g.nx);
                let mut nb = Vec::with_capacity(4);
                if i > 0 {
                    nb.push(k - 1);
                }
                if i + 1 < g.nx {
                    nb.push(k + 1);
                }
                if j > 0 {
                    nb.push(k - g.nx);
                }
                if j + 1 < g.ny {
                    nb.push(k + g.nx);
                }
                for n in nb {
                    if mask.get(n).copied() == Some(kind) && seen.get(n) == Some(&false) {
                        if let Some(s) = seen.get_mut(n) {
                            *s = true;
                        }
                        stack.push(n);
                    }
                }
            }
            let (i, j) = (worst.1 % g.nx, worst.1 / g.nx);
            let h = hm.cell(i, j).map_or(0.0, |c| c.0 as f64);
            let region_area = cells as f64 * area;
            let (c, s, what) = if kind == 1 {
                (
                    code::UNEXPECTED_LEFTOVER,
                    Severity::Warn,
                    "unexpected leftover",
                )
            } else {
                met.ignored_leftover_area_mm2 += region_area;
                (
                    code::IGNORED_LEFTOVER,
                    Severity::Metric,
                    "leftover in a declared ignore region",
                )
            };
            col.push(
                Finding::new(
                    c,
                    s,
                    format!(
                        "{what}: {region_area} mm², up to {} mm above the target",
                        worst.0
                    ),
                )
                .point(g.cx(i), g.cy(j), h)
                .value(worst.0)
                .detail(format!("area_mm2={region_area}")),
            );
        }
        // Parts the declared tabs should hold (step 4b, #335; owner decision 2026-12-06):
        // material at a tab's top joined to the stock's edge, at most `tol.gouge` below it.
        match crate::hold::unheld_parts(hm, &part_h, &e.ignore_regions, self.tol.gouge_mm, cancel) {
            Ok(free) => {
                let at_tag = |tag: u32| {
                    tag.checked_sub(1)
                        .and_then(|t| self.moves.get(t as usize))
                        .copied()
                };
                for u in free {
                    let (fi, line, column) = at_tag(u.cut_tag).unwrap_or((0, 0, 0));
                    // The operations that cut the tab's own material below its top (M2m.11),
                    // in program order; without operation spans, their lines.
                    let cuts: Vec<(usize, usize)> = u
                        .tab_tags
                        .iter()
                        .filter_map(|&t| at_tag(t))
                        .map(|(f, l, _)| (f, l))
                        .collect();
                    let mut ops: Vec<&str> = Vec::new();
                    for &(f, l) in &cuts {
                        if let Some(name) = self.meter.as_ref().and_then(|m| m.op_name(f, l))
                            && !ops.contains(&name)
                        {
                            ops.push(name);
                        }
                    }
                    let by = if !ops.is_empty() {
                        let list: Vec<String> = ops.iter().map(|o| format!("`{o}`")).collect();
                        format!(
                            "; the tab's top is cut by operation{} {}",
                            if ops.len() == 1 { "" } else { "s" },
                            list.join(", ")
                        )
                    } else if !cuts.is_empty() {
                        const LISTED: usize = 5;
                        let list: Vec<String> = cuts
                            .iter()
                            .take(LISTED)
                            .map(|(_, l)| l.to_string())
                            .collect();
                        let more = cuts.len().saturating_sub(LISTED);
                        format!(
                            "; the tab's top is cut by line{} {}{}",
                            if cuts.len() == 1 { "" } else { "s" },
                            list.join(", "),
                            if more > 0 {
                                format!(" and {more} more")
                            } else {
                                String::new()
                            }
                        )
                    } else {
                        String::new()
                    };
                    let mut detail = format!("area_mm2={}", u.area_mm2);
                    if !ops.is_empty() {
                        detail.push_str(&format!("; operations={}", ops.join(",")));
                    }
                    col.push(
                        Finding::new(
                            code::PART_NOT_HELD,
                            Severity::Warn,
                            format!(
                                "a part beside a tab is cut free: its material at the tab's top \
                                 (z = {} mm) does not reach the stock's edge ({} mm² free){by}",
                                u.level, u.area_mm2
                            ),
                        )
                        .at_line(fi, line, column)
                        .point(u.at[0], u.at[1], u.at[2])
                        .value(u.area_mm2)
                        .limit(u.level)
                        .detail(detail),
                    );
                }
            }
            Err(crate::hold::HoldError::Cancelled) => return Err(Cancelled),
            Err(crate::hold::HoldError::TooLarge(n)) => col.push(
                Finding::new(
                    code::UNSUPPORTED,
                    Severity::Block,
                    format!("the tab hold check cannot index {n} cells"),
                )
                .value(n as f64),
            ),
        }
        Ok(met)
    }
}

/// Grid rows the comparison hands to several cores between two runs of checkpoints.
const ROWS_PER_HANDOVER: usize = 16;

/// The tool as the fixture check sees it, grown by `grow` (mm), its tip to be lowered by `grow`
/// by the caller: the column of `CutterShape::grown`, whose flute length follows the wider of
/// flutes and shank, so the column holds the tool moved by up to `grow` with its shank too.
fn column_of(tool: &ToolModel, grow: f64) -> ToolColumn {
    let g = tool.shape.grown(grow);
    ToolColumn {
        radius: g.radius(),
        flute_length: g.flute_length(),
        shank_radius: g.shank_radius(),
    }
}

fn fixture_finding(o: &Obstacle, h: &crate::fixture::FixtureHit, what: &str) -> Finding {
    Finding::new(
        code::FIXTURE_CONTACT,
        Severity::Block,
        format!(
            "{what} move: the {} reaches {} mm below the top of fixture {} ({})",
            if h.shank { "shank" } else { "cutter" },
            h.depth,
            o.index,
            o.name
        ),
    )
    .point(h.at.x, h.at.y, h.at.z)
    .value(h.depth)
    .limit(0.0)
    .detail(format!("fixture {}", o.index))
}

/// Descent angle (degrees from the plane normal to the tool axis +Z) of a direction; negative
/// when it climbs.
fn descent_deg(t: Vec3) -> f64 {
    let horiz = (t.x * t.x + t.y * t.y).sqrt();
    m::atan2(-t.z, horiz) * (180.0 / m::PI)
}

#[derive(Clone)]
pub(crate) struct FileState {
    fi: usize,
    tool: Option<ToolModel>,
    units: bool,
    plane: bool,
    distance: bool,
    first_motion: bool,
    spindle_on: bool,
    rpm: f64,
    removed: f64,
    moves: u64,
    tool_warned: bool,
    /// The index of the event being run in the file's events.
    index: usize,
    /// The reader's `Program::axis_set` (all `None` for a run without checks).
    axis_set: [Option<usize>; 3],
    /// The reader's `Program::rotary_set` (M6.6), in every run that reads the file: it decides
    /// which moves turn a joint, and so which moves cut.
    pub(crate) rotary_set: [Option<usize>; 3],
    /// An M2/M30 was read.
    ended: bool,
    /// The file's arcs were reported as cut to an unstated accuracy (D94): once per file.
    arc_chords_reported: bool,
}

/// Why a laser program's move cannot be judged in the WCS as on a table (M7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartFrame {
    /// The part is turned at either end of the move, or turns during it.
    Turned,
    /// A rotary joint the program has not commanded yet stands anywhere (D66).
    Unknown,
}

/// What the clearance cylinder's rules leave of a rapid's piece (M6.6).
enum CylinderRapid {
    /// A finding stops the move.
    Stop,
    /// Wholly beyond the cylinder: no stock sweep.
    Beyond,
    /// Judged on the stock model: the heightmap's checks at +Z as at any 3-axis rapid, or a
    /// rotary setup's tri-dexel (M6.8).
    PlusZ,
    /// Inside the cylinder, reported as `rapid_clearance`, and judged on the stock model as
    /// `PlusZ` is (#153).
    Inside,
}

/// A table setup's holder check (M6.21): the holder stacks of the tools with holder data,
/// the fixtures as solids, and the stock's top.
#[derive(Debug, Clone)]
struct TableHolder {
    pieces: BTreeMap<u32, Vec<crate::holder::Frustum>>,
    /// `(fixture index, solid)` per fixture, in the WCS.
    fixtures: Vec<(usize, ExactPart)>,
    /// The highest the stock ever stands (its top before any move).
    stock_top: f64,
}

/// The holder pieces against the part and the fixtures, exactly, in a frame where the tool
/// axis is +Z (M6.9 turned, M6.21 as it is): the part more than `gouge_tol` inside a piece (the
/// shank's is a `gouge`, a holder's `holder_contact`), a fixture at all (holder pieces only: the
/// shank's column meets the fixtures already), along a move or over a rapid's whole box
/// (`sweep`, in the frame; review of #605, B2). `back` takes a point of the frame back to the
/// WCS; `frame` ends the part finding's detail (`exact`, `exact, turned`). One finding per
/// piece and solid; a refused search is a finding, never dropped (review of #605, N1).
#[allow(clippy::too_many_arguments)]
fn holder_solids(
    pieces: &[crate::holder::Frustum],
    sections: usize,
    sweep: &HolderSweep,
    part: Option<&ExactPart>,
    fixtures: &[(usize, ExactPart)],
    back: &dyn Fn(Vec3) -> Vec3,
    (frame, gouge_tol, what): (&str, f64, &str),
    fixture_names: &[&str],
    out: &mut Vec<Finding>,
) {
    let z = pathcraft_geom::UnitVec3::Z;
    let contact = |solid: &ExactPart,
                   p: &crate::holder::Frustum,
                   tol: f64|
     -> Result<Option<crate::exact::ExactGouge>, Unsupported> {
        match *sweep {
            HolderSweep::Move(a, b, _) => solid.piece_contact(
                p,
                &PoseSegment {
                    from: Pose::new(a, z),
                    to: Pose::new(b, z),
                },
                tol,
            ),
            HolderSweep::Box(c) => Ok(solid.piece_contact_box(p, &c, tol)),
        }
    };
    let mut unsupported: Option<Unsupported> = None;
    let mut found = |r: Result<Option<crate::exact::ExactGouge>, Unsupported>| match r {
        Ok(g) => g,
        Err(e) => {
            unsupported.get_or_insert(e);
            None
        }
    };
    for p in pieces {
        let name = p.kind.name(sections);
        if let Some(ex) = part
            && let Some(g) = found(contact(ex, p, gouge_tol))
        {
            let at = back(g.at);
            let (code, text) = if p.kind == crate::holder::Kind::Shank {
                (code::GOUGE, "the shank reaches")
            } else {
                (code::HOLDER_CONTACT, "the tool's holder reaches")
            };
            out.push(
                Finding::new(
                    code,
                    Severity::Block,
                    format!("{what} move: {text} {} mm into the part ({name})", g.depth),
                )
                .point(at.x, at.y, at.z)
                .value(g.depth)
                .limit(gouge_tol)
                .detail(format!("{name}, {frame}")),
            );
        }
        if p.kind == crate::holder::Kind::Shank {
            continue;
        }
        for (i, solid) in fixtures {
            if let Some(g) = found(contact(solid, p, 0.0)) {
                let at = back(g.at);
                let fname = fixture_names.get(*i).copied().unwrap_or("");
                out.push(
                    Finding::new(
                        code::FIXTURE_CONTACT,
                        Severity::Block,
                        format!(
                            "{what} move: the {name} reaches {} mm into fixture {i} ({fname})",
                            g.depth
                        ),
                    )
                    .point(at.x, at.y, at.z)
                    .value(g.depth)
                    .limit(0.0)
                    .detail(name.clone()),
                );
            }
        }
    }
    if let Some(e) = unsupported {
        out.push(Finding::new(e.code, Severity::Block, e.message));
    }
}

/// A pose as a report's path point.
fn path_point(p: &Pose) -> crate::report::PathPoint {
    let a = p.axis.get();
    crate::report::PathPoint {
        tip: [p.p.x, p.p.y, p.p.z],
        axis: [a.x, a.y, a.z],
    }
}

/// The report's name of a feed mode.
fn feed_mode_name(m: FeedMode) -> &'static str {
    match m {
        FeedMode::PerMinute => "per_minute",
        FeedMode::InverseTime => "inverse_time",
        FeedMode::PerRevolution => "per_revolution",
    }
}

/// One finding per code and detail, the one of the largest value: a move judged in many
/// pieces (an arc's chords, a turning move's pieces) reports each check once, at its worst.
fn dedup_worst(found: &mut Vec<Finding>) {
    found.sort_by(|a, b| {
        a.code
            .cmp(b.code)
            .then(a.detail.cmp(&b.detail))
            .then(b.value.unwrap_or(0.0).total_cmp(&a.value.unwrap_or(0.0)))
    });
    found.dedup_by(|later, first| later.code == first.code && later.detail == first.detail);
}

/// The descent angle (degrees) of a tip velocity `v` from the plane across the tool axis `u`,
/// `-∞` when it does not descend along `u`.
fn descent_along(v: Vec3, u: Vec3) -> f64 {
    let down = -v.dot(u);
    if down <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let across = (v - u * v.dot(u)).length();
    if across == 0.0 {
        90.0
    } else {
        m::atan2(down, across) * (180.0 / m::PI)
    }
}

/// Whether the tool axis is +Z at both ends of the move.
fn plus_z(s: &PoseSegment) -> bool {
    let z = |p: &Pose| p.axis.get().z >= 1.0 - 1e-12;
    z(&s.from) && z(&s.to)
}

/// How a holder piece moves in [`Run::holder_exact`] (M6.9).
#[derive(Debug, Clone, Copy)]
enum HolderSweep {
    /// Along a move from the first tip to the second, each piece grown by the third value
    /// ([`crate::holder::Frustum::grown`]).
    Move(Vec3, Vec3, f64),
    /// Anywhere in a rapid's box: its eight corners in the order of their bits.
    Box([Vec3; 8]),
}

/// A rotary setup's state (M6.8, D68): the tri-dexel stock and the volume the feed moves
/// removed, which [`RotaryRun::cut`] alone changes, and the checks' data. A checking run and a
/// snapshot run (M6.10, no checks) step the stock with the same code: the checks read the
/// stock (`&TriDexel`) and never decide whether a move cuts.
#[derive(Debug, Clone)]
struct RotaryRun {
    tdx: TriDexel,
    removed: f64,
    /// A box every ray the cuts changed passes through, since it was last taken.
    changed: Option<(Vec3, Vec3)>,
    /// `None` in a snapshot run.
    checks: Option<RotaryChecks>,
}

/// What the rotary checks keep: the part and the workpiece-frame fixtures turned per tool
/// axis, the holder pieces and the machine-frame fixtures.
#[derive(Debug, Clone)]
struct RotaryChecks {
    turned: TurnedCache,
    /// The holder and shank pieces of each tool with holder data (M6.9).
    pieces: BTreeMap<u32, Vec<crate::holder::Frustum>>,
    /// `(fixture index, solid)` per machine-frame fixture, in machine coordinates (M6.9).
    machine_solids: Vec<(usize, ExactPart)>,
}

impl RotaryRun {
    /// The cut of a feed move's piece on the tri-dexel stock: the one place the stock changes.
    fn cut(
        &mut self,
        shape: &CutterShape,
        s: &PoseSegment,
        grow: f64,
    ) -> Result<FeedContact, Unsupported> {
        // The rays the cut may change, as it walks them: the cutter's reach, unbounded along
        // the tool axis (review of #609, B1). Added before the cut, which may change rays and
        // then fail (too many intervals) while the file goes on (review of #609's fixes, S1).
        if let Some(bx) = self.tdx.cut_reach(shape, s, grow) {
            self.changed = Some(match self.changed {
                Some((l, h)) => (l.min(bx.0), h.max(bx.1)),
                None => bx,
            });
        }
        let c = self.tdx.cut(shape, s, grow)?;
        self.removed += c.contact.removed_volume;
        Ok(c)
    }
}

#[cfg(test)]
mod snapshot_cap_tests {
    use super::*;

    /// Review of #609, B3: the count crosses the cap as intervals grow during a pass.
    #[test]
    fn intervals_past_the_cap_are_refused() {
        let mut total = 0u64;
        assert!(add_intervals(&mut total, MAX_SNAPSHOT_CELLS - 1).is_ok());
        assert!(add_intervals(&mut total, 1).is_ok(), "the cap itself fits");
        let e = add_intervals(&mut total, 1).unwrap_err();
        assert_eq!(e.code, code::INVALID_INPUT);
        // Saturating: a huge count cannot wrap back under the cap.
        let mut big = MAX_SNAPSHOT_CELLS;
        assert!(add_intervals(&mut big, u64::MAX).is_err());
        assert_eq!(big, u64::MAX);
    }
}
