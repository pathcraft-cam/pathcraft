//! The shell's settings (the recent files, M2b.5; the panel layout, M2b.9; the tool library,
//! M2b.25; the preferences, M2c.4) in the user's configuration directory, read and written
//! through the desktop `Host` (absolute paths, atomic writes), and the examples of the start
//! screen.
//!
//! The directory is `$PATHCRAFT_CONFIG_DIR` when set, else the platform's: `$XDG_CONFIG_HOME`
//! or `~/.config` on Linux and the BSDs, `~/Library/Application Support` on macOS, `%APPDATA%`
//! on Windows, each with `pathcraft` under it ([`config_dir_from`]). It is made on the first
//! write. The user's own machines are in its `machines/` (`pathcraft_mcp::library`), the tool
//! libraries in its `tool-libraries/` (the shell's `libraries.rs`).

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

    /// A name in a folder (`tool-libraries/a.json`) makes the folder with its first file; a
    /// folder made for a file that then cannot be written is removed again, so the folder is
    /// there only once something was stored in it.
    fn store(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.path(name)?;
        let folder = Path::new(&path)
            .parent()
            .map_or_else(|| self.dir.clone(), Path::to_path_buf);
        let made = !folder.exists();
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let written = self.host.write(&path, bytes);
        if written.is_err() && made && folder != self.dir {
            // Only an empty folder goes; a failure to remove it changes nothing here.
            let _ = std::fs::remove_dir(&folder);
        }
        written.map_err(|e| format!("{path}: {e}"))
    }

    fn names(&self, dir: &str) -> Result<Option<Vec<String>>, String> {
        let folder = self.dir.join(dir);
        let entries = match std::fs::read_dir(&folder) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", folder.display())),
        };
        Ok(Some(
            entries
                .filter_map(Result::ok)
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect(),
        ))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (from, to) = (self.path(from)?, self.path(to)?);
        if !Path::new(&from).is_file() {
            return Err(format!("{from}: the file is not there"));
        }
        // Never over anything that is there, a dangling link or a file made since the caller
        // picked the name included: a hard link fails when `to` exists; the old name then goes.
        std::fs::hard_link(&from, &to).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                format!("{to}: there is a file of that name already")
            }
            _ => format!("{to}: {e}"),
        })?;
        std::fs::remove_file(&from).map_err(|e| {
            format!("{from}: {e} (the library is also kept as {to}; remove one of them by hand)")
        })
    }

    fn folder(&self) -> Option<String> {
        self.dir.to_str().map(str::to_owned)
    }

    /// A built-in example is there whenever its file is in the binary.
    fn exists(&self, path: &str) -> bool {
        match path.strip_prefix(pathcraft_mcp::library::BUILTIN) {
            Some(rest) => pathcraft_mcp::library::builtin_file(rest).is_some(),
            None => Path::new(path).is_file(),
        }
    }

    fn is_dir(&self, path: &str) -> bool {
        !path.starts_with(pathcraft_mcp::library::BUILTIN) && Path::new(path).is_dir()
    }
}

/// The start screen's examples (`pathcraft_mcp::library::examples`): the jobs of
/// `$PATHCRAFT_EXAMPLES` when it is set, else the built-in ones, grouped by kind (M2l.1), each
/// with the fonts it names that `fonts_dir` (`$PATHCRAFT_FONTS_DIR`) does not hold. With none,
/// why.
pub fn examples(given: Option<String>, fonts_dir: Option<&Path>) -> (Vec<Example>, Option<String>) {
    let (mut list, note) = pathcraft_mcp::library::examples(given);
    // Stable: in name order within a group.
    list.sort_by_key(|e| e.kind);
    let list = list
        .into_iter()
        .map(|e| Example {
            missing_fonts: e
                .fonts
                .iter()
                .filter(|f| !font_present(fonts_dir, f))
                .cloned()
                .collect(),
            group: e.kind.label().to_owned(),
            name: e.name,
            job: e.job,
            notes: e.notes,
        })
        .collect();
    (list, note)
}

/// Whether `dir` holds the single-line font `stem` as the engine reads it (`<stem>.svg` or
/// `<stem>.jhf`).
fn font_present(dir: Option<&Path>, stem: &str) -> bool {
    dir.is_some_and(|d| {
        ["svg", "jhf"]
            .iter()
            .any(|ext| d.join(format!("{stem}.{ext}")).is_file())
    })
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

    /// A font the start screen would mark is present when the directory holds it as the
    /// engine reads it, `<stem>.svg` or `<stem>.jhf` (D153).
    #[test]
    fn a_font_is_present_by_either_file() {
        let dir = std::env::temp_dir().join(format!("pathcraft-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!font_present(None, "lines"));
        assert!(!font_present(Some(&dir), "lines"));
        for ext in ["svg", "jhf"] {
            let file = dir.join(format!("lines.{ext}"));
            std::fs::write(&file, "font").unwrap();
            assert!(font_present(Some(&dir), "lines"), "{ext}");
            std::fs::remove_file(&file).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_config_directory_comes_from_the_environment() {
        // Absolute on the platform the test runs on: Windows wants a drive or a share.
        let abs = if cfg!(windows) { r"C:\c" } else { "/c" };
        assert_eq!(
            config_dir_from(&env(&[("PATHCRAFT_CONFIG_DIR", abs), ("HOME", "/h")])),
            Ok(PathBuf::from(abs))
        );
        if cfg!(windows) {
            // A root-relative path depends on the current drive, so it is no absolute path.
            assert!(
                config_dir_from(&env(&[("PATHCRAFT_CONFIG_DIR", "/c")]))
                    .unwrap_err()
                    .contains("not an absolute path")
            );
            assert_eq!(
                config_dir_from(&env(&[("APPDATA", r"C:\a")])),
                Ok(PathBuf::from(r"C:\a").join("pathcraft"))
            );
        }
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
    fn the_store_keeps_files_in_folders_and_lists_them() {
        let dir = std::env::temp_dir().join(format!("pathcraft-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = ConfigStore::new(dir.clone());
        // No folder yet, not even the configuration directory.
        assert_eq!(s.names("tool-libraries"), Ok(None));
        s.store("tool-libraries/b.json", b"b").unwrap();
        s.store("tool-libraries/a.json", b"a").unwrap();
        std::fs::create_dir_all(dir.join("tool-libraries").join("sub.json")).unwrap();
        let mut names = s.names("tool-libraries").unwrap().unwrap();
        names.sort();
        assert_eq!(names, ["a.json", "b.json"]);
        assert_eq!(s.load("tool-libraries/a.json"), Ok(Some(b"a".to_vec())));
        assert_eq!(s.load("tool-libraries/c.json"), Ok(None));
        // An emptied folder is still there.
        std::fs::remove_dir_all(dir.join("tool-libraries")).unwrap();
        std::fs::create_dir_all(dir.join("tool-libraries")).unwrap();
        assert_eq!(s.names("tool-libraries"), Ok(Some(Vec::new())));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder made for a file that cannot be written does not stay: the next start still
    /// finds no folder (the old tools.json is copied then, `libraries.rs`).
    #[test]
    fn a_folder_whose_first_file_fails_is_not_left_behind() {
        let dir = std::env::temp_dir().join(format!("pathcraft-nofolder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = ConfigStore::new(dir.clone());
        s.store("recent.json", b"{}").unwrap();
        // A file name no file system takes.
        let bad = format!("tool-libraries/{}.json", "x".repeat(4000));
        assert!(s.store(&bad, b"{}").is_err());
        assert_eq!(s.names("tool-libraries"), Ok(None));
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// M2i.9: a library set aside is renamed, never over a file that is there; the store's
    /// folder is its directory.
    #[test]
    fn a_rename_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("pathcraft-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = ConfigStore::new(dir.clone());
        assert_eq!(s.folder().as_deref(), dir.to_str());
        s.store("tool-libraries/a.json", b"a").unwrap();
        s.store("tool-libraries/a.json.removed", b"older").unwrap();
        let e = s
            .rename("tool-libraries/a.json", "tool-libraries/a.json.removed")
            .unwrap_err();
        assert!(e.contains("already"), "{e}");
        assert_eq!(s.load("tool-libraries/a.json"), Ok(Some(b"a".to_vec())));
        s.rename("tool-libraries/a.json", "tool-libraries/a.json.removed.1")
            .unwrap();
        assert_eq!(s.load("tool-libraries/a.json"), Ok(None));
        assert_eq!(
            s.load("tool-libraries/a.json.removed.1"),
            Ok(Some(b"a".to_vec()))
        );
        assert_eq!(
            s.load("tool-libraries/a.json.removed"),
            Ok(Some(b"older".to_vec()))
        );
        assert!(
            s.rename("tool-libraries/gone.json", "tool-libraries/x")
                .is_err()
        );
        // A dangling link at the new name is not replaced either.
        #[cfg(unix)]
        {
            let link = dir.join("tool-libraries").join("b.json.removed");
            std::os::unix::fs::symlink(dir.join("nowhere"), &link).unwrap();
            s.store("tool-libraries/b.json", b"b").unwrap();
            assert!(
                s.rename("tool-libraries/b.json", "tool-libraries/b.json.removed")
                    .is_err()
            );
            assert_eq!(s.load("tool-libraries/b.json"), Ok(Some(b"b".to_vec())));
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_examples_are_the_corpus_jobs() {
        let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus");
        let (list, note) = examples(Some(corpus.to_owned()), None);
        assert_eq!(note, None);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"07-pocket-rect"), "{names:?}");
        // In name order within each group (M2l.1).
        assert!(
            list.windows(2)
                .all(|w| w[0].group != w[1].group || w[0].name < w[1].name)
        );
        for e in &list {
            assert!(Path::new(&e.job).is_absolute() && Path::new(&e.job).is_file());
        }
        let pocket = list.iter().find(|e| e.name == "07-pocket-rect").unwrap();
        assert!(pocket.notes.contains("pocket"), "{}", pocket.notes);
        let (list, note) = examples(Some("/no/such/corpus".into()), None);
        assert!(list.is_empty());
        assert!(note.unwrap().contains("PATHCRAFT_EXAMPLES"));
    }
}
