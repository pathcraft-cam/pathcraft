//! Reuse of judged runs (M2e.11, architecture §9 "Reuse"): the session keeps the last run of
//! the pipeline (generate, post, oracle) per job source and setup, and a command that would run
//! the pipeline again on identical inputs takes it instead. `job.run` (a Calculate, an export),
//! `sim.render_png` of a setup's own program and `sim.stock`/`sim.advance` without a simulation
//! all go through [`checked`].
//!
//! **What the key covers.** Everything the pipeline reads: the job as parsed (every field of
//! it: operations, tools, part placements, part `sha256`s, setups), where it comes from
//! (path or session, which part paths and diagnostic locations depend on), the setup, and the
//! machine the job resolves to (inline or from the library). Each part file is read
//! and hashed again on every lookup: a run is reused only while every part file still has the
//! `sha256` the job states, which is exactly when the pipeline would accept it (a changed file
//! is `part_changed`). The oracle's tolerances are compiled in. The pipeline is deterministic
//! (§10), so the same key gives the same program, report, stock and diagnostics, byte for byte.
//!
//! **Golden rule 1.** A [`Run`] holds the [`Judged`] that [`crate::verified::judge`] made on the
//! posted text; reuse never makes one. Files are written only through [`Judged::verified`],
//! from that report, as on a fresh run. A run that failed (an error before or in the oracle) is
//! never kept, so its error comes again from a fresh run.
//!
//! **Bound.** At most one run per job source and setup (a new one replaces the old), at most
//! [`MAX_RUNS`] in all. The stock model and the judged files are shared with the simulation
//! `job.run` keeps for playback, not copied.

use crate::CommandError;
use crate::Ctx;
use crate::load::Loaded;
use crate::load::sibling;
use crate::pipeline;
use crate::pipeline::Generated;
use crate::sha256;
use crate::verified::Judged;
use pathcraft_oracle::VerifyInput;
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

/// The most judged runs a session keeps.
pub const MAX_RUNS: usize = 8;

/// A setup generated, posted and judged ([`pipeline::Checked`]), kept for reuse.
pub(crate) struct Run {
    pub generated: Generated,
    pub dialect: String,
    pub input: Arc<VerifyInput>,
    pub judged: Judged,
    pub lines: Vec<pathcraft_post::ItemLines>,
}

impl From<pipeline::Checked> for Run {
    fn from(c: pipeline::Checked) -> Self {
        Run {
            generated: c.generated,
            dialect: c.dialect,
            input: Arc::new(c.input),
            judged: c.judged,
            lines: c.lines,
        }
    }
}

impl Run {
    /// The run as simulation playback keeps it (`sim.stock`), sharing its files and stock.
    pub(crate) fn simulation(&self, limits: crate::cycle_time::Limits) -> crate::sim::Simulation {
        let (files, pass, final_stock) = self.judged.playback_parts();
        let line_moves = crate::sim::line_moves(&self.generated.program, &self.lines, &files);
        crate::sim::Simulation {
            setup: self.generated.setup_id.clone(),
            files,
            input: Arc::clone(&self.input),
            pass,
            final_stock,
            limits,
            play: None,
            line_moves: line_moves.into(),
            blank: self
                .judged
                .laser_onto()
                .and_then(|onto| crate::sim::blank_stock(&self.input, onto))
                .map(Arc::new),
        }
    }
}

/// The SHA-256 of everything a run depends on.
type Key = [u8; 32];

/// The judged runs of a session, oldest first.
#[derive(Default)]
pub struct Runs {
    entries: VecDeque<Entry>,
    /// How often the pipeline ran through [`checked`] in this session.
    pipeline_runs: u64,
}

struct Entry {
    /// The job source's label and the setup id: one run each.
    slot: (String, String),
    key: Key,
    run: Arc<Run>,
}

impl fmt::Debug for Runs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runs")
            .field("kept", &self.entries.len())
            .field("pipeline_runs", &self.pipeline_runs)
            .finish()
    }
}

impl Runs {
    /// How often a command of this session ran the pipeline (generate, post, oracle) rather
    /// than reusing a judged run.
    pub fn pipeline_runs(&self) -> u64 {
        self.pipeline_runs
    }

    /// How many judged runs the session keeps.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn get(&self, key: &Key) -> Option<Arc<Run>> {
        self.entries
            .iter()
            .find(|e| e.key == *key)
            .map(|e| Arc::clone(&e.run))
    }

    fn insert(&mut self, slot: (String, String), key: Key, run: Arc<Run>) {
        self.entries.retain(|e| e.slot != slot);
        while self.entries.len() >= MAX_RUNS {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { slot, key, run });
    }
}

/// Appends `bytes` with its length first, so no two field sequences give the same stream.
fn field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// The key of setup `setup` of `loaded`; `None` when there is no reusable run for it: a part
/// file cannot be read or does not have the `sha256` the job states (the pipeline then fails
/// as it would).
fn key(ctx: &Ctx, loaded: &Loaded, setup: usize) -> Option<Key> {
    let job = &loaded.job;
    let mut s = Vec::new();
    field(&mut s, b"pathcraft.reuse/1");
    field(&mut s, loaded.label().as_bytes());
    field(&mut s, &[u8::from(loaded.session)]);
    field(&mut s, loaded.path.as_deref().unwrap_or("").as_bytes());
    field(&mut s, job.setups.get(setup)?.id.as_bytes());
    // `Debug` prints every field (JSON leaves defaults out) and every number exactly (`-0.0`
    // too), so different jobs give different text. A part's anchor (D87) only says how its
    // pose is expressed, and no run reads it: it is left out, so a new anchor keeps the run.
    let mut keyed = job.clone();
    for p in &mut keyed.parts {
        p.anchor = pathcraft_job::Anchor::FileZero;
    }
    field(&mut s, format!("{keyed:?}").as_bytes());
    let machine = format!("{:?}", job.resolve_machine(&ctx.machines));
    field(&mut s, machine.as_bytes());
    for part in &job.parts {
        let path = sibling(loaded.path.as_deref(), &part.source.path);
        let bytes = ctx.host.read(&path).ok()?;
        if sha256::hex(&bytes) != part.source.sha256 {
            return None;
        }
        field(&mut s, path.as_bytes());
    }
    Some(sha256::digest(&s))
}

/// The judged run of a setup: the session's when it was made from identical inputs, else a
/// fresh run of the pipeline ([`pipeline::check_setup`]), kept for the next call. Errors are
/// the pipeline's and are never kept.
pub(crate) fn checked(
    ctx: &mut Ctx,
    loaded: &Loaded,
    setup: Option<&str>,
) -> Result<Arc<Run>, CommandError> {
    let found = pipeline::setup_index(loaded, setup)
        .ok()
        .and_then(|i| Some((loaded.job.setups.get(i)?.id.clone(), key(ctx, loaded, i)?)));
    if let Some((_, k)) = &found
        && let Some(run) = ctx.session.runs.get(k)
    {
        return Ok(run);
    }
    ctx.session.runs.pipeline_runs = ctx.session.runs.pipeline_runs.saturating_add(1);
    let run = Arc::new(Run::from(pipeline::check_setup(ctx, loaded, setup)?));
    if let Some((setup_id, k)) = found {
        ctx.session
            .runs
            .insert((loaded.label(), setup_id), k, Arc::clone(&run));
    }
    Ok(run)
}
