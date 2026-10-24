//! Local crash reports for the last-resort guard (architecture §13).
//!
//! [`install`] sets a panic hook that records the panic's message, place and stack trace on the
//! panicking thread, and the directory reports go to. [`crate::invoke_guarded`] then writes one
//! report per caught panic: the error, the stack trace, the PathCraft version and the platform.
//! A report never holds command params, part data or file contents, and every path in it is
//! reduced to its file name. Nothing is sent anywhere; the user decides whether to attach a
//! report to an issue.

use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

/// What the hook saw of a panic.
#[derive(Debug, Clone, Default)]
pub struct PanicInfo {
    pub message: String,
    /// `file.rs:line:column` of the panic, path reduced to the file name.
    pub location: String,
    pub backtrace: String,
}

thread_local! {
    static LAST: RefCell<Option<PanicInfo>> = const { RefCell::new(None) };
}

static DIR: OnceLock<PathBuf> = OnceLock::new();
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Installs the panic hook and sets the report directory (created when the first report is
/// written). The first call wins; later calls change nothing.
pub fn install(dir: PathBuf) {
    if DIR.set(dir).is_err() {
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        let message = payload_text(info.payload());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", file_name(l.file()), l.line(), l.column()))
            .unwrap_or_default();
        eprintln!(
            "pathcraft: internal error at {location}: {}",
            sanitize(&message)
        );
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        LAST.with(|l| {
            if let Ok(mut l) = l.try_borrow_mut() {
                *l = Some(PanicInfo {
                    message,
                    location,
                    backtrace,
                });
            }
        });
    }));
}

/// The report directory: `$PATHCRAFT_CRASH_DIR`, else `pathcraft-crash` in the temporary
/// directory.
pub fn default_dir() -> PathBuf {
    std::env::var_os("PATHCRAFT_CRASH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("pathcraft-crash"))
}

/// The text of a panic payload (`&str` or `String`; anything else is "unknown panic").
pub fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// The panic the hook recorded on this thread since the last call, if any.
pub(crate) fn take() -> Option<PanicInfo> {
    LAST.with(|l| l.try_borrow_mut().ok().and_then(|mut l| l.take()))
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Reduces every path in `text` to its file name: each space-separated word containing `/` or
/// `\` keeps only what follows the last separator (`/home/me/part.stl:3` → `part.stl:3`).
pub fn sanitize(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.split(' ')
                .map(|w| {
                    if w.contains(['/', '\\']) {
                        file_name(w)
                    } else {
                        w
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The report text for a panic in command `id`.
pub fn report_text(id: &str, p: &PanicInfo) -> String {
    format!(
        "PathCraft crash report\n\
         version: {}\n\
         platform: {}-{}\n\
         command: {}\n\
         error: {}\n\
         location: {}\n\
         \n\
         backtrace:\n{}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        sanitize(id),
        sanitize(&p.message),
        p.location,
        sanitize(&p.backtrace),
    )
}

/// Writes the report into the installed directory; `None` when [`install`] was not called or
/// the write failed (the command fails with `internal_panic` either way).
pub(crate) fn write_report(id: &str, p: &PanicInfo) -> Option<PathBuf> {
    let dir = DIR.get()?;
    write_report_in(dir, id, p).ok()
}

fn write_report_in(dir: &Path, id: &str, p: &PanicInfo) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("crash-{}-{n}.txt", std::process::id()));
    crate::host::write_atomic(&path, report_text(id, p).as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_reduced_to_file_names() {
        assert_eq!(
            sanitize("cannot read /home/me/secret/part.stl: bad\n   at C:\\src\\x.rs:3:9"),
            "cannot read part.stl: bad\n   at x.rs:3:9"
        );
        assert_eq!(sanitize("no paths here"), "no paths here");
    }

    #[test]
    fn a_report_has_version_platform_error_and_no_paths() {
        let p = PanicInfo {
            message: "index out of range in /home/me/job.json".into(),
            location: "verify.rs:10:5".into(),
            backtrace: "   0: f\n             at /home/me/src/lib.rs:1:1".into(),
        };
        let t = report_text("job.run", &p);
        assert!(t.contains(&format!("version: {}", env!("CARGO_PKG_VERSION"))));
        assert!(t.contains(std::env::consts::OS));
        assert!(t.contains("command: job.run"));
        assert!(t.contains("error: index out of range in job.json"));
        assert!(t.contains("at lib.rs:1:1"));
        assert!(!t.contains("/home"));
        let dir = std::env::temp_dir().join(format!("pathcraft-crash-test-{}", std::process::id()));
        let path = write_report_in(&dir, "job.run", &p).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), t);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
