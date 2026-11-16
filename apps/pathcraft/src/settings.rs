//! The shell's settings (the recent files, M2b.5; the panel layout, M2b.9; the tool library,
//! M2b.25; the preferences, M2c.4) in the user's configuration directory, read and written
//! through the desktop `Host` (absolute paths, atomic writes), and the examples of the start
//! screen.
//!
//! The directory is `$PATHCRAFT_CONFIG_DIR` when set, else the platform's: `$XDG_CONFIG_HOME`
//! or `~/.config` on Linux and the BSDs, `~/Library/Application Support` on macOS, `%APPDATA%`
//! on Windows, each with `pathcraft` under it ([`config_dir_from`]). It is made on the first
//! write. The user's own machines are in its `machines/` (`pathcraft_mcp::library`).

use crate::host::DesktopHost;
use pathcraft_engine::Host;
use pathcraft_ui_egui::files::Example;
use pathcraft_ui_egui::files::Settings;
use std::path::Path;
use std::path::PathBuf;

/// The configuration directory from the environment (`get` reads a variable); the CLI's user
/// machines are looked up in the same one (`pathcraft_mcp::library`).
pub use pathcraft_mcp::library::config_dir_from;

/// The settings files in a directory, through the desktop host.
pub struct ConfigStore {
    dir: PathBuf,
    host: DesktopHost,
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        ConfigStore {
            dir,
            host: DesktopHost,
        }
    }

    fn path(&self, name: &str) -> Result<String, String> {
        let p = self.dir.join(name);
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{}: the path is not valid text", p.display()))
    }
}

impl Settings for ConfigStore {
    fn load(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let path = self.path(name)?;
        if !Path::new(&path).exists() {
            return Ok(None);
        }
        self.host
            .read(&path)
            .map(Some)
            .map_err(|e| format!("{path}: {e}"))
    }

    fn store(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.path(name)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        self.host
            .write(&path, bytes)
            .map_err(|e| format!("{path}: {e}"))
    }

    /// A built-in example is there whenever its file is in the binary.
    fn exists(&self, path: &str) -> bool {
        match path.strip_prefix(pathcraft_mcp::library::BUILTIN) {
            Some(rest) => pathcraft_mcp::library::builtin_file(rest).is_some(),
            None => Path::new(path).is_file(),
        }
    }
}

/// The start screen's examples (`pathcraft_mcp::library::examples`): the jobs of
/// `$PATHCRAFT_EXAMPLES` when it is set, else the built-in ones. With none, why.
pub fn examples(given: Option<String>) -> (Vec<Example>, Option<String>) {
    let (list, note) = pathcraft_mcp::library::examples(given);
    let list = list
        .into_iter()
        .map(|e| Example {
            name: e.name,
            job: e.job,
            notes: e.notes,
        })
        .collect();
    (list, note)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: BTreeMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn the_config_directory_comes_from_the_environment() {
        assert_eq!(
            config_dir_from(&env(&[("PATHCRAFT_CONFIG_DIR", "/c"), ("HOME", "/h")])),
            Ok(PathBuf::from("/c"))
        );
        assert!(
            config_dir_from(&env(&[("PATHCRAFT_CONFIG_DIR", "c")]))
                .unwrap_err()
                .contains("not an absolute path")
        );
        assert!(
            config_dir_from(&env(&[]))
                .unwrap_err()
                .contains("PATHCRAFT_CONFIG_DIR")
        );
        if cfg!(all(unix, not(target_os = "macos"))) {
            assert_eq!(
                config_dir_from(&env(&[("HOME", "/h")])),
                Ok(PathBuf::from("/h/.config/pathcraft"))
            );
            assert_eq!(
                config_dir_from(&env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")])),
                Ok(PathBuf::from("/x/pathcraft"))
            );
            // A relative XDG_CONFIG_HOME is ignored, as the XDG spec says.
            assert_eq!(
                config_dir_from(&env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "x")])),
                Ok(PathBuf::from("/h/.config/pathcraft"))
            );
        }
    }

    #[test]
    fn the_store_writes_into_a_new_directory_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("pathcraft-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = ConfigStore::new(dir.join("nested"));
        assert_eq!(s.load("recent.json"), Ok(None));
        s.store("recent.json", b"{}").unwrap();
        assert_eq!(s.load("recent.json"), Ok(Some(b"{}".to_vec())));
        let file = dir.join("nested").join("recent.json");
        assert!(s.exists(file.to_str().unwrap()));
        assert!(!s.exists(dir.join("nope").to_str().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_examples_are_the_corpus_jobs() {
        let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus");
        let (list, note) = examples(Some(corpus.to_owned()));
        assert_eq!(note, None);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"07-pocket-rect"), "{names:?}");
        assert!(names.windows(2).all(|w| w[0] < w[1]));
        for e in &list {
            assert!(Path::new(&e.job).is_absolute() && Path::new(&e.job).is_file());
        }
        let pocket = list.iter().find(|e| e.name == "07-pocket-rect").unwrap();
        assert!(pocket.notes.contains("pocket"), "{}", pocket.notes);
        let (list, note) = examples(Some("/no/such/corpus".into()));
        assert!(list.is_empty());
        assert!(note.unwrap().contains("PATHCRAFT_EXAMPLES"));
    }
}
