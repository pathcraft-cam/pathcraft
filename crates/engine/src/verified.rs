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
use pathcraft_oracle::OpSpan;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::Heightmap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The name of each file of a posted sequence, from the files' T numbers in the order to run
/// them. The one rule for naming a program's files: the report's findings, `job.run`'s paths
/// (`out.nc` becomes `out.<name>.nc`) and the goldens all use it.
///
/// * Every tool has one file: `T1`, `T2`, ….
/// * A tool comes back (the post starts a file at every tool change, so two files carry its
///   number): every file gets its place in the sequence first, `1.T1`, `2.T2`, `3.T1`, with
///   leading zeros to one width, so the names are distinct and sort in the order to run them.
pub(crate) fn file_labels(tools: &[u32]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    if tools.iter().all(|t| seen.insert(*t)) {
        return tools.iter().map(|t| format!("T{t}")).collect();
    }
    let width = tools.len().to_string().len();
    tools
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{:0width$}.T{t}", i.saturating_add(1)))
        .collect()
}

/// Posted programs by T number, the oracle's report on them as one sequence, and its final
/// stock model. The fields are private, so the report always belongs to these files.
pub(crate) struct Judged {
    /// The file names the report uses ([`file_labels`]), one per file.
    names: Vec<String>,
    files: Vec<(u32, String)>,
    report: Report,
    /// `None` when the oracle could not model the stock. Shared with simulation playback.
    stock: Option<Arc<Heightmap>>,
    /// The files exactly as the oracle judged them, for simulation playback (`sim.stock`),
    /// which returns no G-code.
    program_files: Arc<[ProgramFile]>,
    /// Judged by the oracle's laser checks ([`judge_laser`]), which keep no stock model: the 3D
    /// parts its operations burn onto, in the workpiece frame; `None` for any other setup.
    laser: Option<Arc<[Arc<pathcraft_mesh::Mesh>]>>,
}

/// The files of a [`Judged`] whose report passed (no `block` finding); only
/// [`Judged::verified`] makes one.
pub(crate) struct Verified<'a> {
    names: &'a [String],
    files: &'a [(u32, String)],
}

/// Runs the oracle on `files` (T number and posted text, in order) as one sequence, with the
/// lines each operation wrote (`operations`, for the radial engagement per operation,
/// oracle.md §2 step 3c; none: the whole program's); `cancelled` once `cancel` is set, at the
/// oracle's next checkpoint.
#[cfg(test)]
pub(crate) fn judge(
    files: Vec<(u32, String)>,
    input: &VerifyInput,
    operations: &[OpSpan],
    cancel: &Cancel,
) -> Result<Judged, CommandError> {
    judge_threads(files, input, Some(operations), &[], cancel)
}

/// [`judge`] for a setup that cuts threads (oracle.md §2c): the oracle judges the thread
/// region against `threads`, the analytic threads the job's `thread` operations cut
/// ([`crate::pipeline::thread_specs`]); with none, the same as [`judge`]. `operations: None`
/// measures no radial engagement (a rotary setup's, which the oracle does not measure).
pub(crate) fn judge_threads(
    files: Vec<(u32, String)>,
    input: &VerifyInput,
    operations: Option<&[OpSpan]>,
    threads: &[pathcraft_oracle::thread::ThreadSpec],
    cancel: &Cancel,
) -> Result<Judged, CommandError> {
    let tools: Vec<u32> = files.iter().map(|(tool, _)| *tool).collect();
    let names = file_labels(&tools);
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
        pathcraft_oracle::verify_threads(&program_files, input, operations, threads, cancel)
            .map_err(|_| crate::cancelled())?;
    #[cfg(test)]
    probe::judged();
    Ok(Judged {
        names,
        files,
        report,
        stock: stock.map(Arc::new),
        program_files: program_files.into(),
        laser: None,
    })
}

/// [`judge`] for a laser setup's files (`laser`, oracle.md §2b): the oracle's laser checks, a
/// projected line's focus against its surface among them (`focus`, D159), with no stock model (a laser removes nothing the oracle models). A laser file carries no T
/// number: its name is `laser`, or `<k>.laser` in a sequence of several.
pub(crate) fn judge_laser(
    files: Vec<(u32, String)>,
    input: &VerifyInput,
    laser: &pathcraft_oracle::LaserInput,
    focus: &pathcraft_oracle::FocusInput,
    onto: Vec<Arc<pathcraft_mesh::Mesh>>,
    cancel: &Cancel,
) -> Result<Judged, CommandError> {
    let names: Vec<String> = if files.len() == 1 {
        vec!["laser".to_owned()]
    } else {
        let width = files.len().to_string().len();
        (1..=files.len())
            .map(|i| format!("{i:0width$}.laser"))
            .collect()
    };
    let program_files: Vec<ProgramFile> = files
        .iter()
        .zip(&names)
        .map(|((_, text), name)| ProgramFile {
            name: name.clone(),
            text: text.clone().into_bytes(),
            tool: None,
        })
        .collect();
    let report = pathcraft_oracle::verify_laser_focus_cancellable(
        &program_files,
        input,
        laser,
        focus,
        cancel,
    )
    .map_err(|_| crate::cancelled())?;
    #[cfg(test)]
    probe::judged();
    Ok(Judged {
        names,
        files,
        report,
        stock: None,
        program_files: program_files.into(),
        laser: Some(onto.into()),
    })
}

impl Judged {
    /// The parts a laser setup burns onto, when the oracle's laser checks judged the files
    /// ([`judge_laser`]); `None` for any other setup.
    pub(crate) fn laser_onto(&self) -> Option<&[Arc<pathcraft_mesh::Mesh>]> {
        self.laser.as_deref()
    }

    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    pub(crate) fn report(&self) -> &Report {
        &self.report
    }

    /// The files, when the oracle passed them.
    pub(crate) fn verified(&self) -> Option<Verified<'_>> {
        self.report.pass.then_some(Verified {
            names: &self.names,
            files: &self.files,
        })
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

    /// The name of each file ([`file_labels`]), in the files' order.
    pub(crate) fn names(&self) -> &[String] {
        self.names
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

#[cfg(test)]
mod tests {
    use super::file_labels;

    #[test]
    fn files_are_named_by_tool_and_by_their_order_when_a_tool_comes_back() {
        assert_eq!(file_labels(&[]), Vec::<String>::new());
        assert_eq!(file_labels(&[3]), ["T3"]);
        assert_eq!(file_labels(&[1, 2, 7]), ["T1", "T2", "T7"]);
        // A tool with two files: every file says where it is in the sequence.
        assert_eq!(file_labels(&[1, 2, 1]), ["1.T1", "2.T2", "3.T1"]);
        let ten = file_labels(&[1, 2, 1, 2, 1, 2, 1, 2, 1, 2]);
        assert_eq!((ten[0].as_str(), ten[9].as_str()), ("01.T1", "10.T2"));
        // Distinct, and sorted by name is the order to run them.
        let mut sorted = ten.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, ten);
    }
}
