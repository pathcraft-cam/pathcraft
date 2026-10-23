//! The CLI's `Host`: the local file system, with atomic writes (architecture §13).

use pathcraft_engine::Host;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

pub struct FsHost;

impl Host for FsHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| e.to_string())
    }

    /// Writes a temporary file next to the target, then renames it over the target, so a failed
    /// or interrupted command never leaves a partial file behind.
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let target = Path::new(path);
        let name = target
            .file_name()
            .ok_or_else(|| format!("{path} is not a file path"))?;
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
        result.map_err(|e| format!("cannot write {path}: {e}"))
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
