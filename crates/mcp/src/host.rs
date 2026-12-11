//! File access for the front ends: atomic writes, a machine directory, and the MCP server's
//! `RootedHost`, which confines every read and write to the workspace roots (architecture §9).

use pathcraft_engine::Host;
use pathcraft_job::Machine;
use std::collections::BTreeMap;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

/// The largest file a host reads (1 GiB); a bigger file is an error, not an allocation.
pub const MAX_READ_BYTES: u64 = 1 << 30;

/// Whether no file is at `path` (a dangling link is there, and fails to read).
pub fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// Reads a whole file, refusing files above `MAX_READ_BYTES`.
pub fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(MAX_READ_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_READ_BYTES {
        return Err(format!("the file is larger than {MAX_READ_BYTES} bytes"));
    }
    Ok(bytes)
}

/// Writes a temporary file next to the target, then renames it over the target, so a failed
/// or interrupted command never leaves a partial file behind (§13).
pub fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let shown = target.display();
    let name = target
        .file_name()
        .ok_or_else(|| format!("{shown} is not a file path"))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp: PathBuf = target.with_file_name(tmp_name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("cannot write {shown}: {e}"))
}

/// Loads every `*.json` in `dir` as a machine definition (`library::machine_files`); a bad
/// file is reported, not skipped silently. The front ends load the whole library with
/// `library::load_library`.
pub fn load_machines(dir: &str) -> (BTreeMap<String, Machine>, Vec<String>) {
    let (files, problems) = crate::library::machine_files(Path::new(dir));
    let machines = files.into_iter().map(|(_, m)| (m.id.clone(), m)).collect();
    (machines, problems)
}

/// The MCP server's host: files only inside the workspace roots.
///
/// Every path is resolved (symlinks, `..`) before the root check: a read canonicalises the
/// file, a write canonicalises the parent directory and writes the file name inside it, so
/// neither a `..` nor a symlink reaches outside a root. A relative path is taken relative to
/// the first root, never to the current directory. Without a root every access is refused.
#[derive(Debug, Clone)]
pub struct RootedHost {
    roots: Vec<PathBuf>,
}

impl RootedHost {
    /// Canonicalises each root; a root that does not exist or is not a directory is an error.
    pub fn new<P: AsRef<Path>>(roots: &[P]) -> Result<Self, String> {
        let mut out = Vec::new();
        for r in roots {
            let r = r.as_ref();
            let c = std::fs::canonicalize(r)
                .map_err(|e| format!("workspace root {}: {e}", r.display()))?;
            if !c.is_dir() {
                return Err(format!("workspace root {} is not a directory", r.display()));
            }
            out.push(c);
        }
        Ok(RootedHost { roots: out })
    }

    /// The canonical roots, in the order given.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    fn first_root(&self) -> Result<&Path, String> {
        self.roots.first().map(PathBuf::as_path).ok_or_else(|| {
            "file access is refused: the MCP server was started without a workspace root \
             (pathcraft-cli mcp --root <dir>)"
                .to_owned()
        })
    }

    fn absolute(&self, path: &str) -> Result<PathBuf, String> {
        let root = self.first_root()?;
        if path.is_empty() {
            return Err("empty path".to_owned());
        }
        let p = Path::new(path);
        Ok(if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        })
    }

    fn check_inside(&self, path: &str, resolved: &Path) -> Result<(), String> {
        if self.roots.iter().any(|r| resolved.starts_with(r)) {
            return Ok(());
        }
        let roots: Vec<String> = self.roots.iter().map(|r| r.display().to_string()).collect();
        Err(format!(
            "{path} resolves to {}, which is outside the workspace roots ({})",
            resolved.display(),
            roots.join(", ")
        ))
    }

    /// The canonical path of an existing file inside a root.
    pub fn resolve_read(&self, path: &str) -> Result<PathBuf, String> {
        let abs = self.absolute(path)?;
        let c = std::fs::canonicalize(&abs).map_err(|e| format!("cannot resolve {path}: {e}"))?;
        self.check_inside(path, &c)?;
        Ok(c)
    }

    /// The target of a write: the canonical parent directory, inside a root, plus the file name.
    pub fn resolve_write(&self, path: &str) -> Result<PathBuf, String> {
        let abs = self.absolute(path)?;
        let name = abs
            .file_name()
            .ok_or_else(|| format!("{path} is not a file path"))?;
        let parent = abs
            .parent()
            .ok_or_else(|| format!("{path} is not a file path"))?;
        let c = std::fs::canonicalize(parent)
            .map_err(|e| format!("cannot resolve the directory of {path}: {e}"))?;
        self.check_inside(path, &c)?;
        Ok(c.join(name))
    }
}

impl Host for RootedHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        read_capped(&self.resolve_read(path)?)
    }

    /// Only inside a root: whether a file outside one exists is not the agent's to learn.
    fn absent(&self, path: &str) -> bool {
        self.resolve_write(path).is_ok_and(|p| absent(&p))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        write_atomic(&self.resolve_write(path)?, bytes)
    }
}
