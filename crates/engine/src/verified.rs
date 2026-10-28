//! G-code the oracle passed (golden rule 1). Commands write and return G-code only through a
//! [`Verified`], and only [`judge`] makes the [`Judged`] that hands one out: it runs the oracle
//! on the exact text it keeps, so no output path can carry text the oracle has not judged, or
//! text that another report judged.

use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::Heightmap;

/// Posted programs by T number, the oracle's report on them as one sequence, and its final
/// stock model. The fields are private, so the report always belongs to these files.
pub(crate) struct Judged {
    /// The file names the report uses (`T1`, `T2`, …), one per file.
    names: Vec<String>,
    files: Vec<(u32, String)>,
    report: Report,
    /// `None` when the oracle could not model the stock.
    stock: Option<Heightmap>,
    /// The files exactly as the oracle judged them, for simulation playback (`sim.stock`),
    /// which returns no G-code.
    program_files: Vec<ProgramFile>,
}

/// The files of a [`Judged`] whose report passed (no `block` finding); only
/// [`Judged::verified`] makes one.
pub(crate) struct Verified<'a> {
    files: &'a [(u32, String)],
}

/// Runs the oracle on `files` (T number and posted text, in order) as one sequence.
pub(crate) fn judge(files: Vec<(u32, String)>, input: &VerifyInput) -> Judged {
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
    let (report, stock) = pathcraft_oracle::verify_sequence_with_stock(&program_files, input);
    Judged {
        names,
        files,
        report,
        stock,
        program_files,
    }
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

    /// The report and the stock model, for commands that write no G-code.
    pub(crate) fn into_report_and_stock(self) -> (Report, Option<Heightmap>) {
        (self.report, self.stock)
    }

    /// What simulation playback needs (`sim.stock`, which writes and returns no G-code): the
    /// files as the oracle judged them, whether they passed, and the final stock model.
    pub(crate) fn playback_parts(&self) -> (Vec<ProgramFile>, bool, Option<Heightmap>) {
        (
            self.program_files.clone(),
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
