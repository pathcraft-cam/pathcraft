//! The CLI's `Host`: the local file system, with atomic writes (architecture §13).

use pathcraft_engine::Host;
use pathcraft_mcp::host::read_capped;
use pathcraft_mcp::host::write_atomic;
use std::path::Path;

/// Paths are used as given, relative to the current directory (the MCP server confines them
/// to its workspace roots instead, `pathcraft_mcp::host::RootedHost`).
pub struct FsHost;

impl Host for FsHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        read_capped(Path::new(path))
    }

    fn absent(&self, path: &str) -> bool {
        pathcraft_mcp::host::absent(Path::new(path))
    }

    /// Writes a temporary file next to the target, then renames it over the target, so a failed
    /// or interrupted command never leaves a partial file behind.
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        write_atomic(Path::new(path), bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_atomically_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("pathcraft-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("out.nc");
        let p = p.to_str().unwrap();
        let mut h = FsHost;
        h.write(p, b"G21\n").unwrap();
        h.write(p, b"G21\nG90\n").unwrap();
        assert_eq!(h.read(p).unwrap(), b"G21\nG90\n");
        // No temporary file is left behind.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(
            h.write(dir.join("missing/x.nc").to_str().unwrap(), b"x")
                .is_err()
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
