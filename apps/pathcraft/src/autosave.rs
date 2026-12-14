//! The autosave folder (M2i.10, `pathcraft_ui_egui::autosave`): `autosave/` in the
//! configuration directory, beside the settings.
//!
//! Each running PathCraft writes one file, `<slot>.json` (`pathcraft.autosave/1`), where the
//! slot is the start time and the process id, and holds an exclusive lock on `<slot>.lock`
//! (the standard library's file lock: `flock` on Unix, `LockFileEx` on Windows) for as long as
//! it runs. The system lets a lock go with its process, however it ended, so a file whose lock
//! can be taken was left by a PathCraft that is gone, and one whose lock cannot belongs to one
//! that runs and is never offered. The files found so are locked by the PathCraft that found
//! them until it is done with them, so two starting at once do not both offer one.
//!
//! The writes run in order on a thread of their own, so a large job never holds the window;
//! of several writes waiting, only the last is made. Each is atomic (`write_atomic`: a
//! temporary file renamed over the target). A file to set aside is renamed
//! `<name>.bad-<unix time>`, which is never read again. Without the thread, autosave is off
//! with a start-up notice.

use pathcraft_mcp::host::read_capped;
use pathcraft_mcp::host::write_atomic;
use pathcraft_ui_egui::autosave::AutosaveStore;
use pathcraft_ui_egui::autosave::Left;
use pathcraft_ui_egui::autosave::MAX_AUTOSAVE_BYTES;
use pathcraft_ui_egui::autosave::Snapshot;
use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// The folder's name in the configuration directory.
pub const FOLDER: &str = "autosave";

/// The most files left behind that are offered (the oldest first); more is a notice.
pub const MAX_LEFT: usize = 16;

/// Seconds since 1970, UTC; none when the clock is before it.
// When an autosave file was written is what the recovery prompt shows and what names a file
// set aside; it never reaches a command's result, a job or G-code (architecture §10).
#[allow(clippy::disallowed_methods)]
pub fn now_unix() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

enum Work {
    /// The snapshot, and the slot's file.
    Write(Snapshot, PathBuf),
    Remove(PathBuf),
    /// A file left behind, and its lock.
    Discard(PathBuf, PathBuf),
}

/// The autosave folder of one running PathCraft.
pub struct DirStore {
    dir: PathBuf,
    slot: String,
    /// This session's lock, held while it runs.
    own: Option<File>,
    /// The locks of the files left behind this session took.
    held: BTreeMap<String, File>,
    work: Option<mpsc::Sender<Work>>,
    failed: mpsc::Receiver<String>,
    thread: Option<JoinHandle<()>>,
    /// Failures found on the UI's side (a lock, a rename).
    failures: Vec<String>,
    max_bytes: usize,
}

impl DirStore {
    /// The folder in `config` (made on the first write) and this session's slot, with the
    /// writing thread; why autosave cannot run, if it cannot.
    pub fn open(config: &Path) -> Result<DirStore, String> {
        DirStore::with_limit(config, MAX_AUTOSAVE_BYTES)
    }

    fn with_limit(config: &Path, max_bytes: usize) -> Result<DirStore, String> {
        let dir = config.join(FOLDER);
        let slot = format!("{}-{}", now_unix().unwrap_or_default(), std::process::id());
        let (work, todo) = mpsc::channel::<Work>();
        let (report, failed) = mpsc::channel::<String>();
        let folder = dir.clone();
        let thread = std::thread::Builder::new()
            .name("pathcraft-autosave".to_owned())
            .spawn(move || writer(&folder, max_bytes, &todo, &report))
            .map_err(|e| format!("autosave is off: no thread for it ({e})"))?;
        Ok(DirStore {
            dir,
            slot,
            own: None,
            held: BTreeMap::new(),
            work: Some(work),
            failed,
            thread: Some(thread),
            failures: Vec::new(),
            max_bytes,
        })
    }

    /// The folder.
    #[cfg(test)]
    fn dir(&self) -> &Path {
        &self.dir
    }

    /// Takes this session's lock (before its first write).
    fn lock_own(&mut self) {
        if self.own.is_some() {
            return;
        }
        match lock(&self.dir, &self.slot) {
            Ok(Some(f)) => self.own = Some(f),
            Ok(None) => self
                .failures
                .push(format!("{}: the lock is held", self.slot)),
            Err(e) => self.failures.push(e),
        }
    }

    /// This session's file.
    fn target(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.slot))
    }

    fn send(&mut self, w: Work) {
        let sent = self.work.as_ref().is_some_and(|tx| tx.send(w).is_ok());
        if !sent {
            self.failures
                .push("the autosave thread has stopped".to_owned());
        }
    }
}

/// Opens (makes) `<slot>.lock` in `dir` and takes its lock: `None` when another process holds
/// it.
fn lock(dir: &Path, slot: &str) -> Result<Option<File>, String> {
    let path = dir.join(format!("{slot}.lock"));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

/// The writing thread: the work in order; of writes that follow one another, the last.
fn writer(
    dir: &Path,
    max_bytes: usize,
    todo: &mpsc::Receiver<Work>,
    report: &mpsc::Sender<String>,
) {
    while let Ok(first) = todo.recv() {
        let mut batch = vec![first];
        batch.extend(todo.try_iter());
        let mut batch = batch.into_iter().peekable();
        while let Some(w) = batch.next() {
            let result = match w {
                Work::Write(..) if matches!(batch.peek(), Some(Work::Write(..))) => Ok(()),
                Work::Write(s, target) => write(dir, &target, &s, max_bytes),
                Work::Remove(target) => remove(&target),
                // The file before its lock, so no start finds the file without one.
                Work::Discard(file, lock) => {
                    let r = remove(&file);
                    let _ = std::fs::remove_file(lock);
                    r
                }
            };
            if let Err(e) = result {
                // The UI's end is gone only while PathCraft closes.
                let _ = report.send(e);
            }
        }
    }
}

fn write(dir: &Path, target: &Path, s: &Snapshot, max_bytes: usize) -> Result<(), String> {
    let bytes = s.to_bytes(now_unix().unwrap_or_default())?;
    if bytes.len() > max_bytes {
        return Err(format!(
            "the job is larger than {max_bytes} bytes, more than an autosave file holds"
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_atomic(target, &bytes)
}

fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

impl AutosaveStore for DirStore {
    fn left(&mut self) -> Vec<Left> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                self.failures.push(format!("{}: {e}", self.dir.display()));
                return Vec::new();
            }
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                n.ends_with(".json") && !n.starts_with('.') && *n != format!("{}.json", self.slot)
            })
            .collect();
        names.sort();
        let mut left = Vec::new();
        for name in names {
            if left.len() >= MAX_LEFT {
                self.failures.push(format!(
                    "more than {MAX_LEFT} autosave files are in {}; the others wait",
                    self.dir.display()
                ));
                break;
            }
            let stem = name.strip_suffix(".json").unwrap_or(&name).to_owned();
            match lock(&self.dir, &stem) {
                // A PathCraft that runs writes it.
                Ok(None) => continue,
                Ok(Some(f)) => {
                    self.held.insert(name.clone(), f);
                }
                Err(e) => {
                    self.failures.push(e);
                    continue;
                }
            }
            let path = self.dir.join(&name);
            let bytes = match std::fs::metadata(&path) {
                Ok(m) if m.len() > self.max_bytes as u64 => {
                    Err(format!("it is larger than {} bytes", self.max_bytes))
                }
                Ok(_) => read_capped(&path),
                Err(e) => Err(e.to_string()),
            };
            left.push(Left { id: name, bytes });
        }
        left
    }

    fn write(&mut self, snapshot: Snapshot) {
        self.lock_own();
        let target = self.target();
        self.send(Work::Write(snapshot, target));
    }

    fn remove(&mut self) {
        let target = self.target();
        self.send(Work::Remove(target));
    }

    fn discard(&mut self, id: &str) {
        // The lock goes with the file, after it.
        let stem = id.strip_suffix(".json").unwrap_or(id);
        let lock = self.dir.join(format!("{stem}.lock"));
        let file = self.dir.join(id);
        self.send(Work::Discard(file, lock));
        self.held.remove(id);
    }

    fn set_aside(&mut self, id: &str) -> String {
        let kept = format!("{id}.bad-{}", now_unix().unwrap_or_default());
        if let Err(e) = std::fs::rename(self.dir.join(id), self.dir.join(&kept)) {
            self.failures.push(format!(
                "cannot rename {} to {kept}: {e}",
                self.dir.join(id).display()
            ));
        }
        if self.held.remove(id).is_some() {
            let stem = id.strip_suffix(".json").unwrap_or(id);
            let _ = std::fs::remove_file(self.dir.join(format!("{stem}.lock")));
        }
        kept
    }

    fn failures(&mut self) -> Vec<String> {
        let mut all = std::mem::take(&mut self.failures);
        all.extend(self.failed.try_iter());
        all
    }

    fn now_unix(&self) -> Option<u64> {
        now_unix()
    }
}

impl Drop for DirStore {
    /// The work sent is done, then this session's lock goes (its file went with a clean exit;
    /// after a crash both stay, and the lock is free).
    fn drop(&mut self) {
        self.work = None;
        if let Some(t) = self.thread.take()
            && t.join().is_err()
        {
            eprintln!("pathcraft: the autosave thread failed");
        }
        if self.own.take().is_some() {
            let _ = std::fs::remove_file(self.dir.join(format!("{}.lock", self.slot)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pathcraft-autosave-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn snapshot(name: &str) -> Snapshot {
        Snapshot {
            job: json!({ "meta": { "name": name } }),
            path: Some("/jobs/plate.pcjob.json".into()),
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|e| {
                e.filter_map(Result::ok)
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    /// Waits for the writing thread by dropping the store (its work is done first).
    fn settle(s: DirStore) {
        drop(s);
    }

    #[test]
    fn writes_into_its_own_slot_and_removes_it() {
        let config = temp("slot");
        let mut s = DirStore::open(&config).unwrap();
        let slot = s.slot.clone();
        s.write(snapshot("a"));
        s.write(snapshot("b"));
        s.remove();
        s.write(snapshot("c"));
        assert!(s.failures().is_empty());
        let dir = s.dir().to_owned();
        settle(s);
        // Only the store's folder is written: its file and nothing beside the job's.
        assert_eq!(files(&config), [FOLDER]);
        assert_eq!(files(&dir), [format!("{slot}.json")]);
        let bytes = std::fs::read(dir.join(format!("{slot}.json"))).unwrap();
        let found = pathcraft_ui_egui::autosave::parse("x", &bytes).unwrap();
        assert_eq!(found.job["meta"]["name"], json!("c"));
        assert_eq!(found.path.as_deref(), Some("/jobs/plate.pcjob.json"));
        std::fs::remove_dir_all(&config).unwrap();
    }

    #[test]
    fn a_running_sessions_file_is_not_left_and_a_gone_ones_is() {
        let config = temp("left");
        let mut first = DirStore::open(&config).unwrap();
        // Another slot of the same process, as another PathCraft would have.
        first.slot = "1-1".into();
        first.write(snapshot("running"));
        let mut second = DirStore::open(&config).unwrap();
        second.slot = "2-2".into();
        // Wait for the first's write.
        while files(first.dir()).iter().all(|f| f != "1-1.json") {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(second.left(), []);
        // The first one crashed: its lock went with it (here: dropped without removing its
        // file, as a crash leaves it).
        first.work = None;
        drop(first.own.take());
        drop(first);
        let left = second.left();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "1-1.json");
        let found =
            pathcraft_ui_egui::autosave::parse(&left[0].id, left[0].bytes.as_ref().unwrap())
                .unwrap();
        assert_eq!(found.job["meta"]["name"], json!("running"));
        // A third start while the second holds it is not offered it.
        let mut third = DirStore::open(&config).unwrap();
        third.slot = "3-3".into();
        assert_eq!(third.left(), []);
        // Discarded: the file and its lock go.
        second.discard("1-1.json");
        settle(second);
        assert!(
            !files(&config.join(FOLDER))
                .iter()
                .any(|f| f.starts_with("1-1"))
        );
        std::fs::remove_dir_all(&config).unwrap();
    }

    #[test]
    fn an_oversized_file_is_unreadable_and_set_aside_not_deleted() {
        let config = temp("big");
        let dir = config.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("9-9.json"), vec![b' '; 200]).unwrap();
        std::fs::write(dir.join("8-8.json"), b"{ not json").unwrap();
        let mut s = DirStore::with_limit(&config, 100).unwrap();
        let left = s.left();
        assert_eq!(left.len(), 2);
        assert!(
            left[1]
                .bytes
                .as_ref()
                .unwrap_err()
                .contains("larger than 100")
        );
        let kept = s.set_aside("9-9.json");
        assert!(kept.starts_with("9-9.json.bad-"), "{kept}");
        assert!(dir.join(&kept).is_file());
        assert!(!dir.join("9-9.json").exists());
        // A job too large to write is a failure, not a file.
        s.slot = "7-7".into();
        s.write(Snapshot {
            job: json!({ "meta": { "name": "x".repeat(200) } }),
            path: None,
        });
        drop(s.work.take());
        if let Some(t) = s.thread.take() {
            t.join().unwrap();
        }
        let failures = s.failures();
        assert!(
            failures[0].contains("larger than 100 bytes"),
            "{failures:?}"
        );
        assert!(!dir.join("7-7.json").exists());
        drop(s);
        // Set aside, never offered again.
        let mut again = DirStore::open(&config).unwrap();
        let ids: Vec<String> = again.left().into_iter().map(|l| l.id).collect();
        assert_eq!(ids, ["8-8.json"]);
        drop(again);
        std::fs::remove_dir_all(&config).unwrap();
    }
}
