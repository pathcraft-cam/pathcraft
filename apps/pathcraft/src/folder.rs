//! The system's file manager behind the shell's `FileManager` (M2b.23, architecture §9.1): the
//! export toast's *Show folder*. No library: the platform's own program that opens a folder
//! (`xdg-open` on Linux and the BSDs, `open` on macOS, `explorer` on Windows), started and not
//! waited for, so the window never waits on the file manager. It runs no registry command.

use pathcraft_ui_egui::files::FileManager;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;

/// The program that shows a folder in the file manager here.
pub fn opener() -> &'static str {
    if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

/// Why `dir` is not shown, before anything is started: it must be an absolute path to a
/// folder that is there.
fn check(dir: &str) -> Result<(), String> {
    let p = Path::new(dir);
    if !p.is_absolute() {
        return Err(format!("{dir} is not an absolute path"));
    }
    if !p.is_dir() {
        return Err(format!("{dir} is not a folder (was it moved or deleted?)"));
    }
    Ok(())
}

/// The platform's file manager.
pub struct NativeFolders;

impl FileManager for NativeFolders {
    fn show_folder(&mut self, dir: &str) -> Result<(), String> {
        check(dir)?;
        let program = opener();
        let mut child = Command::new(program)
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{program} could not be started: {e}"))?;
        // Reaped on a thread of its own. If no thread can be started, the folder still opens;
        // the finished process is left to the system until the app ends.
        let _ = std::thread::Builder::new()
            .name("show-folder".to_owned())
            .spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A relative path or a folder that is not there is refused before anything starts.
    #[test]
    fn only_an_existing_absolute_folder_is_shown() {
        assert!(
            check("relative/dir")
                .unwrap_err()
                .contains("not an absolute path")
        );
        let gone = std::env::temp_dir().join(format!("pathcraft-gone-{}", std::process::id()));
        let gone = gone.to_str().unwrap();
        assert!(check(gone).unwrap_err().contains("is not a folder"));
        assert!(NativeFolders.show_folder(gone).is_err());
        let here = std::env::temp_dir();
        assert_eq!(check(here.to_str().unwrap()), Ok(()));
        assert!(!opener().is_empty());
    }
}
