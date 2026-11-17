//! The native open, save and folder dialogs (M2b.5, M2c.4, architecture §9.1): rfd behind the
//! shell's `FileDialog`, each starting in the request's directory. The dialog only picks a
//! path; the shell runs the command.
//!
//! On Linux rfd asks the XDG desktop portal over D-Bus (libdbus, loaded at run time), and falls
//! back to the `zenity` program when no portal answers; on Windows and macOS it shows the
//! system's dialog. The dialog is modal and runs on the UI thread, which waits for it.
//!
//! rfd reports a failure only through the `log` crate and returns the same `None` as for a
//! cancel. So the app installs a logger that keeps rfd's warnings and errors while a dialog is
//! open, and a dialog that ends with errors after the last fallback is a failure the shell shows
//! (golden rule 2), not a silent cancel.

use log::Level;
use log::LevelFilter;
use log::Log;
use log::Metadata;
use log::Record;
use pathcraft_ui_egui::files::DialogRequest;
use pathcraft_ui_egui::files::FileDialog;
use pathcraft_ui_egui::files::Picked;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

/// At most this many log records are kept per dialog.
const MAX_RECORDS: usize = 32;

/// rfd's log records while a dialog is open.
struct Capture {
    active: AtomicBool,
    records: Mutex<Vec<(Level, String)>>,
}

static CAPTURE: Capture = Capture {
    active: AtomicBool::new(false),
    records: Mutex::new(Vec::new()),
};

impl Log for Capture {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        m.level() <= Level::Warn && m.target().starts_with("rfd")
    }

    fn log(&self, record: &Record<'_>) {
        if !self.active.load(Ordering::Relaxed) || !self.enabled(record.metadata()) {
            return;
        }
        let mut r = self.records.lock().unwrap_or_else(|p| p.into_inner());
        if r.len() < MAX_RECORDS {
            r.push((record.level(), record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

/// Installs the logger that hears rfd (once, before the window opens). Nothing else in the app
/// logs through `log` for anyone to read, so it keeps only rfd's warnings and errors; another
/// logger already set is left alone, and then dialog failures look like cancels.
pub fn install_capture() {
    if log::set_logger(&CAPTURE).is_ok() {
        log::set_max_level(LevelFilter::Warn);
    }
}

fn begin() {
    CAPTURE
        .records
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clear();
    CAPTURE.active.store(true, Ordering::Relaxed);
}

fn end() -> Vec<(Level, String)> {
    CAPTURE.active.store(false, Ordering::Relaxed);
    std::mem::take(&mut *CAPTURE.records.lock().unwrap_or_else(|p| p.into_inner()))
}

/// rfd's native dialogs.
pub struct NativeDialog;

impl FileDialog for NativeDialog {
    fn open(&mut self, request: &DialogRequest) -> Picked {
        run(request, Pick::File)
    }

    fn save(&mut self, request: &DialogRequest) -> Picked {
        run(request, Pick::Save)
    }

    fn folder(&mut self, request: &DialogRequest) -> Picked {
        run(request, Pick::Folder)
    }
}

/// What a dialog picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    File,
    Save,
    /// A folder (the Preferences' default folders, M2c.4).
    Folder,
}

/// The name of the filter an open dialog ends with, so a file whose extension no other filter
/// matches (a mixed-case `Part.Stp` on Linux, see [`filter_extensions`]) can still be picked;
/// the command that opens it judges the file.
pub const ALL_FILES: &str = "All files";

/// A dialog's filters as rfd gets them: the request's own, and for an open dialog
/// [`ALL_FILES`] last.
fn filter_list(r: &DialogRequest, save: bool) -> Vec<(&'static str, Vec<String>)> {
    let mut out: Vec<(&'static str, Vec<String>)> = r
        .filters
        .iter()
        .map(|f| (f.name, filter_extensions(f.extensions)))
        .collect();
    if !save {
        out.push((ALL_FILES, vec!["*".to_owned()]));
    }
    out
}

fn dialog(r: &DialogRequest, save: bool) -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new().set_title(r.title);
    for (name, extensions) in filter_list(r, save) {
        d = d.add_filter(name, &extensions);
    }
    // Only a directory that is there: a built-in example's (`builtin:…`) is not.
    if let Some(dir) = r
        .directory
        .as_deref()
        .filter(|d| std::path::Path::new(d).is_dir())
    {
        d = d.set_directory(dir);
    }
    if let Some(name) = &r.file_name {
        d = d.set_file_name(name);
    }
    d
}

/// The extensions a filter passes to rfd. On Linux rfd hands the XDG portal (and zenity) the
/// glob `*.<ext>`, which GTK matches with case, so a CAD export named `PART.STP` would be hidden
/// by the STEP filter: there each extension goes in lower and in upper case. A mixed-case name
/// (`Part.Stp`) is picked under [`ALL_FILES`] or dropped; both take any case like `part.import`.
/// Windows and macOS match extensions without case, so there the list stays as it is.
fn filter_extensions(extensions: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in extensions {
        let variants = if cfg!(any(target_os = "windows", target_os = "macos")) {
            vec![(*e).to_owned()]
        } else {
            vec![e.to_ascii_lowercase(), e.to_ascii_uppercase()]
        };
        for v in variants {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

fn run(request: &DialogRequest, pick: Pick) -> Picked {
    begin();
    // A panic inside the dialog library must not take the window down with it.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let d = dialog(request, pick == Pick::Save);
        match pick {
            Pick::File => d.pick_file(),
            Pick::Save => d.save_file(),
            Pick::Folder => d.pick_folder(),
        }
    }));
    let records = end();
    match result {
        Ok(path) => classify(path, &records),
        Err(payload) => Picked::Failed(format!(
            "the file dialog stopped with an internal error: {}",
            pathcraft_mcp::crash::sanitize(&pathcraft_mcp::crash::payload_text(payload.as_ref()))
        )),
    }
}

/// The shell's answer from rfd's result and what rfd logged meanwhile: a path (if it is text),
/// a failure when errors were logged after the last fallback rfd tried, else a cancel.
fn classify(path: Option<PathBuf>, records: &[(Level, String)]) -> Picked {
    if let Some(p) = path {
        return match p.into_os_string().into_string() {
            Ok(s) => Picked::Path(s),
            Err(os) => Picked::Failed(format!(
                "{}: the path is not valid text; rename the file or its directory",
                os.to_string_lossy()
            )),
        };
    }
    let fallback = records
        .iter()
        .rposition(|(l, m)| *l == Level::Warn && m.contains("fallback"));
    let after = fallback.map_or(0, |i| i.saturating_add(1));
    let errors: Vec<&str> = records
        .iter()
        .enumerate()
        .filter(|(i, (l, _))| *l == Level::Error && *i >= after)
        .map(|(_, (_, m))| m.as_str())
        .collect();
    if errors.is_empty() {
        return Picked::Cancelled;
    }
    let before: Vec<&str> = records
        .iter()
        .take(after)
        .filter(|(l, _)| *l == Level::Error)
        .map(|(_, m)| m.as_str())
        .collect();
    let mut why = errors.join("; ");
    if !before.is_empty() {
        why = format!("{} (before that: {})", why, before.join("; "));
    }
    if cfg!(target_os = "linux") {
        why.push_str(
            "; on Linux the dialog needs the XDG desktop portal (xdg-desktop-portal with a \
             backend such as -gtk or -kde) or the zenity program",
        );
    }
    Picked::Failed(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_told_apart_from_a_cancel() {
        let path = |s: &str| Some(PathBuf::from(s));
        assert_eq!(
            classify(path("/w/a.json"), &[]),
            Picked::Path("/w/a.json".into())
        );
        // A cancel logs nothing.
        assert_eq!(classify(None, &[]), Picked::Cancelled);
        // The portal failed, zenity came up and the user cancelled it: a cancel.
        let portal = (
            Level::Error,
            "Can't connect to a portal: libdbus-1.so not found".to_owned(),
        );
        let fallback = (Level::Warn, "Using zenity fallback".to_owned());
        assert_eq!(
            classify(None, &[portal.clone(), fallback.clone()]),
            Picked::Cancelled
        );
        // The portal and zenity both failed: a failure naming both.
        let zenity = (
            Level::Error,
            "Failed to pick file with zenity: No such file or directory (os error 2)".to_owned(),
        );
        let Picked::Failed(why) = classify(None, &[portal.clone(), fallback, zenity]) else {
            panic!("a failure");
        };
        assert!(why.starts_with("Failed to pick file with zenity"), "{why}");
        assert!(why.contains("libdbus-1.so not found"), "{why}");
        // Errors without a fallback: a failure.
        assert!(matches!(classify(None, &[portal]), Picked::Failed(_)));
        // A picked path with an error logged on the way still counts.
        let uri = (Level::Error, "Ignoring uri".to_owned());
        assert_eq!(
            classify(path("/w/b.stl"), &[uri]),
            Picked::Path("/w/b.stl".into())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_text_is_a_failure() {
        use std::os::unix::ffi::OsStringExt;
        let p = PathBuf::from(std::ffi::OsString::from_vec(b"/w/\xff.json".to_vec()));
        assert!(
            matches!(classify(Some(p), &[]), Picked::Failed(e) if e.contains("not valid text"))
        );
    }

    /// An open dialog ends with *All files*, so a mixed-case `Part.Stp` that no filter's glob
    /// matches on Linux can still be picked now that no path is typed; a save dialog does not.
    #[test]
    fn open_dialogs_end_with_all_files() {
        let request = DialogRequest {
            title: "Import part",
            filters: pathcraft_ui_egui::files::PART_FILTERS,
            directory: None,
            file_name: None,
        };
        let open = filter_list(&request, false);
        assert_eq!(open.len(), request.filters.len() + 1);
        assert_eq!(open.last(), Some(&(ALL_FILES, vec!["*".to_owned()])));
        let save = filter_list(&request, true);
        assert_eq!(save.len(), request.filters.len());
        assert!(save.iter().all(|(name, _)| *name != ALL_FILES));
    }

    /// The STEP filter shows `PART.STP` on Linux, where the portal's globs keep case.
    #[test]
    fn filters_list_upper_case_extensions_where_globs_keep_case() {
        let step = pathcraft_ui_egui::files::PART_FILTERS
            .iter()
            .find(|f| f.name.starts_with("STEP"))
            .unwrap();
        let got = filter_extensions(step.extensions);
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert_eq!(got, ["step", "stp"]);
        } else {
            assert_eq!(got, ["step", "STEP", "stp", "STP"]);
        }
        let all = pathcraft_ui_egui::files::PART_FILTERS[0].extensions;
        let got = filter_extensions(all);
        for e in all {
            assert!(got.iter().any(|g| g == e), "{e}");
        }
        if !cfg!(any(target_os = "windows", target_os = "macos")) {
            assert!(got.iter().any(|g| g == "3MF"), "{got:?}");
        }
    }

    #[test]
    fn the_logger_keeps_only_rfd_while_a_dialog_is_open() {
        let rec = |target: &str, level: Level| {
            CAPTURE.log(
                &Record::builder()
                    .target(target)
                    .level(level)
                    .args(format_args!("m"))
                    .build(),
            )
        };
        rec("rfd::backend", Level::Error);
        begin();
        rec("rfd::backend", Level::Error);
        rec("rfd::backend", Level::Debug);
        rec("wgpu_core", Level::Error);
        for _ in 0..100 {
            rec("rfd", Level::Warn);
        }
        let got = end();
        assert_eq!(got.len(), MAX_RECORDS);
        assert_eq!(got[0], (Level::Error, "m".to_owned()));
        rec("rfd", Level::Error);
        assert!(end().is_empty());
    }
}
