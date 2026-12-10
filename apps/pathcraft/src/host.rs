//! The desktop `Host` (architecture §9): the local file system, with atomic writes (§13).

use pathcraft_engine::Host;
use pathcraft_mcp::host::read_capped;
use pathcraft_mcp::host::write_atomic;
use std::path::Path;

/// Files by absolute path. The desktop app's paths come from its file dialogs and job files;
/// a relative path would depend on the directory the app happened to start in (a launcher's
/// is often `/` or the home directory), so it is refused with an error.
pub struct DesktopHost;

fn absolute(path: &str) -> Result<&Path, String> {
    let p = Path::new(path);
    if p.is_absolute() {
        Ok(p)
    } else {
        Err(format!(
            "{path}: the desktop app needs an absolute path, not one relative to the directory \
             it was started in"
        ))
    }
}

impl Host for DesktopHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        read_capped(absolute(path)?)
    }

    fn absent(&self, path: &str) -> bool {
        absolute(path).is_ok_and(pathcraft_mcp::host::absent)
    }

    /// Writes a temporary file next to the target, then renames it over the target, so a failed
    /// or interrupted command never leaves a partial file behind.
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        write_atomic(absolute(path)?, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_atomically_reads_back_and_refuses_relative_paths() {
        let dir = std::env::temp_dir().join(format!("pathcraft-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("out.nc");
        let p = p.to_str().unwrap();
        let mut h = DesktopHost;
        h.write(p, b"G21\n").unwrap();
        h.write(p, b"G21\nG90\n").unwrap();
        assert_eq!(h.read(p).unwrap(), b"G21\nG90\n");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(h.read("out.nc").unwrap_err().contains("absolute path"));
        assert!(
            h.write("out.nc", b"x")
                .unwrap_err()
                .contains("absolute path")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
