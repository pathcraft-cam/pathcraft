//! *Send to machine*'s host (M2k.1, D148, `pathcraft_ui_egui::send`): the app's cache folder,
//! where the verified program is written for the user's G-code sender, and the sender started
//! with the shell's `start_process` (no shell, not waited for).
//!
//! The cache folder is the platform's: `$XDG_CACHE_HOME` or `~/.cache` on Linux and the BSDs,
//! `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows, each with `pathcraft` under it
//! ([`cache_dir_from`]). It is made on the first send. Its files are never deleted by PathCraft,
//! since a sender may read one after PathCraft closed; the next send of the same job
//! overwrites it.

use pathcraft_ui_egui::send::SendHost;
use std::path::PathBuf;

/// An absolute path from the variable `name`; `None` when it is unset, empty or relative.
fn absolute_var(get: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    get(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The cache folder from the environment (`get` reads a variable).
pub fn cache_dir_from(get: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    let base = if cfg!(windows) {
        absolute_var(get, "LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute_var(get, "HOME").map(|h| h.join("Library").join("Caches"))
    } else {
        absolute_var(get, "XDG_CACHE_HOME")
            .or_else(|| absolute_var(get, "HOME").map(|h| h.join(".cache")))
    };
    base.map(|b| b.join("pathcraft"))
        .ok_or_else(|| "no cache folder (no HOME, XDG_CACHE_HOME or LOCALAPPDATA)".to_owned())
}

/// The desktop's cache folder and program start.
pub struct NativeSend {
    /// The cache folder, or why there is none.
    dir: Result<PathBuf, String>,
}

impl NativeSend {
    pub fn new(dir: Result<PathBuf, String>) -> Self {
        NativeSend { dir }
    }
}

impl SendHost for NativeSend {
    fn folder(&mut self) -> Result<String, String> {
        let dir = self.dir.clone()?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("{} cannot be made: {e}", dir.display()))?;
        dir.to_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{} is not valid text", dir.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn the_cache_folder_comes_from_the_environment() {
        if cfg!(windows) {
            assert_eq!(
                cache_dir_from(&env(&[("LOCALAPPDATA", r"C:\l")])),
                Ok(PathBuf::from(r"C:\l").join("pathcraft"))
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(
                cache_dir_from(&env(&[("HOME", "/h")])),
                Ok(PathBuf::from("/h/Library/Caches/pathcraft"))
            );
        } else {
            assert_eq!(
                cache_dir_from(&env(&[("HOME", "/h")])),
                Ok(PathBuf::from("/h/.cache/pathcraft"))
            );
            assert_eq!(
                cache_dir_from(&env(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/x")])),
                Ok(PathBuf::from("/x/pathcraft"))
            );
            // A relative XDG_CACHE_HOME is ignored, as the XDG spec says.
            assert_eq!(
                cache_dir_from(&env(&[("HOME", "/h"), ("XDG_CACHE_HOME", "x")])),
                Ok(PathBuf::from("/h/.cache/pathcraft"))
            );
        }
        assert!(
            cache_dir_from(&env(&[]))
                .unwrap_err()
                .contains("no cache folder")
        );
    }

    /// The folder is made on the first send; without one, the send says why.
    #[test]
    fn the_folder_is_made_when_it_is_asked_for() {
        let dir = std::env::temp_dir()
            .join(format!("pathcraft-cache-{}", std::process::id()))
            .join("pathcraft");
        let mut host = NativeSend::new(Ok(dir.clone()));
        assert_eq!(host.folder().ok().as_deref(), dir.to_str());
        assert!(dir.is_dir());
        assert_eq!(
            host.folder().ok().as_deref(),
            dir.to_str(),
            "made once, then used"
        );
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        let mut none = NativeSend::new(Err("no cache folder".to_owned()));
        assert_eq!(none.folder(), Err("no cache folder".to_owned()));
    }
}
