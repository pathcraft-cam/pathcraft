//! G-code the oracle passed (golden rule 1). Commands write and return G-code only through a
//! [`Verified`], and only [`judge`] makes the [`Judged`] that hands one out: it runs the oracle
//! on the exact text it keeps, so no output path can carry text the oracle has not judged, or
//! text that another report judged.
//!
//! The oracle checks the command's cancellation token as it goes (docs/oracle.md §2 step 3,
//! "Cancellation"): a cancelled [`judge`] returns `cancelled` and makes no [`Judged`], so a
//! verification the cancel cut short is never a report, never a pass, and nothing keeps it.

use crate::Cancel;
use crate::CommandError;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::Heightmap;
use std::sync::Arc;

/// Posted programs by T number, the oracle's report on them as one sequence, and its final
/// stock model. The fields are private, so the report always belongs to these files.
pub(crate) struct Judged {
    /// The file names the report uses (`T1`, `T2`, …), one per file.
    names: Vec<String>,
    files: Vec<(u32, String)>,
    report: Report,
    /// `None` when the oracle could not model the stock. Shared with simulation playback.
    stock: Option<Arc<Heightmap>>,
    /// The files exactly as the oracle judged them, for simulation playback (`sim.stock`),
    /// which returns no G-code.
    program_files: Arc<[ProgramFile]>,
}

/// The files of a [`Judged`] whose report passed (no `block` finding); only
/// [`Judged::verified`] makes one.
pub(crate) struct Verified<'a> {
    files: &'a [(u32, String)],
}

/// Runs the oracle on `files` (T number and posted text, in order) as one sequence; `cancelled`
/// once `cancel` is set, at the oracle's next checkpoint.
pub(crate) fn judge(
    files: Vec<(u32, String)>,
    input: &VerifyInput,
    cancel: &Cancel,
) -> Result<Judged, CommandError> {
    let names: Vec<String> = files.iter().map(|(tool, _)| format!("T{tool}")).collect();
    let program_files: Vec<ProgramFile> = files
        .iter()
        .zip(&names)
        .map(|((tool, text), name)| ProgramFile {
            name: name.clone(),
            text: text.clone().into_bytes(),
            tool: Some(*tool),
        })
        .collect();
    let (report, stock) =
        pathcraft_oracle::verify_sequence_cancellable(&program_files, input, cancel)
            .map_err(|_| crate::cancelled())?;
    #[cfg(test)]
    probe::judged();
    Ok(Judged {
        names,
        files,
        report,
        stock: stock.map(Arc::new),
        program_files: program_files.into(),
    })
}

impl Judged {
    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    pub(crate) fn report(&self) -> &Report {
        &self.report
    }

    /// The files, when the oracle passed them.
    pub(crate) fn verified(&self) -> Option<Verified<'_>> {
        self.report.pass.then_some(Verified { files: &self.files })
    }

    /// The report and the stock model (the engine's tests).
    #[cfg(test)]
    pub(crate) fn into_report_and_stock(self) -> (Report, Option<Heightmap>) {
        (self.report, self.stock.map(Arc::unwrap_or_clone))
    }

    /// The oracle's final stock model, for commands that write no G-code (`sim.render_png`).
    pub(crate) fn stock(&self) -> Option<&Arc<Heightmap>> {
        self.stock.as_ref()
    }

    /// What simulation playback needs (`sim.stock`, which writes and returns no G-code): the
    /// files as the oracle judged them, whether they passed, and the final stock model, shared.
    pub(crate) fn playback_parts(&self) -> (Arc<[ProgramFile]>, bool, Option<Arc<Heightmap>>) {
        (
            Arc::clone(&self.program_files),
            self.report.pass,
            self.stock.clone(),
        )
    }
}

impl Verified<'_> {
    pub(crate) fn files(&self) -> &[(u32, String)] {
        self.files
    }
}

/// Test-only count of the oracle runs on this thread that ended in a report ([`judge`]; a
/// cancelled one is not counted): the engine's tests check that a reused run (`crate::reuse`)
/// judges nothing again.
#[cfg(test)]
pub(crate) mod probe {
    use std::cell::Cell;

    thread_local! {
        static JUDGED: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn judged() {
        JUDGED.with(|n| n.set(n.get().saturating_add(1)));
    }

    /// How often [`super::judge`] ran on this thread.
    pub(crate) fn count() -> usize {
        JUDGED.with(Cell::get)
    }
}
