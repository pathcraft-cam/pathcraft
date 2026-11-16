//! `cargo xtask dist`: the portable zip of the host platform (M5.28). It builds both executables
//! in release mode, puts them in one folder with the licence texts (LICENSE-MIT, LICENSE-APACHE,
//! NOTICE, ATTRIBUTION.md, and the licences of egui's bundled fonts, D45), starts the packed CLI
//! from an empty directory with no `PATHCRAFT_*` variable (it must name its version and list the
//! built-in machines), and zips the folder into `<target>/dist/pathcraft-<version>-<host>.zip`.
//!
//! Source: PKWARE APPNOTE.TXT 6.3.10 (the .ZIP file format): local file header (4.3.7), central
//! directory header (4.3.12), end of central directory record (4.3.16), general purpose bit 11
//! for UTF-8 names (4.4.4), MS-DOS date and time (4.4.6), external attributes (4.4.15).
//! The entries are Deflate-compressed (flate2, already in the graph through png), stamped
//! 1980-01-01 00:00 and written in a fixed order, so the same files give the same zip.

use serde_json::Value;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// The licence texts of egui's bundled fonts, in `epaint_default_fonts`'s `fonts/` (ATTRIBUTION.md,
/// "egui's bundled fonts are used (D45)").
const FONT_LICENCES: &[&str] = &[
    "UFL.txt",
    "OFL.txt",
    "Hack-Regular.txt",
    "emoji-icon-font-mit-license.txt",
    "egui-icons.txt",
];

/// The repository's licence files, at the top of the folder.
const LICENCES: &[&str] = &["LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md"];

/// The executables.
const BINARIES: &[&str] = &["pathcraft", "pathcraft-cli"];

/// One file of the archive: its path inside the zip, its bytes, and whether it is executable.
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
    pub executable: bool,
}

fn u16_of(n: usize, what: &str) -> Result<u16, String> {
    u16::try_from(n).map_err(|_| format!("zip: {what} {n} is too large for a zip without ZIP64"))
}

fn u32_of(n: usize, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("zip: {what} {n} is too large for a zip without ZIP64"))
}

/// The zip of `entries`, Deflate-compressed, in the given order.
pub fn zip(entries: &[Entry]) -> Result<Vec<u8>, String> {
    // 1980-01-01 00:00, the earliest MS-DOS date: no build time in the archive.
    const TIME: u16 = 0;
    const DATE: u16 = (1 << 5) | 1;
    const VERSION: u16 = 20;
    const UTF8_NAMES: u16 = 1 << 11;
    const DEFLATE: u16 = 8;
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for e in entries {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(&e.bytes)
            .map_err(|err| format!("zip: {}: {err}", e.name))?;
        let packed = enc
            .finish()
            .map_err(|err| format!("zip: {}: {err}", e.name))?;
        let mut crc = flate2::Crc::new();
        crc.update(&e.bytes);
        let crc = crc.sum();
        let name = e.name.as_bytes();
        let offset = u32_of(out.len(), "offset")?;
        let csize = u32_of(packed.len(), "compressed size")?;
        let usize_ = u32_of(e.bytes.len(), "size")?;
        let name_len = u16_of(name.len(), "name length")?;
        // Local file header (4.3.7).
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        for v in [VERSION, UTF8_NAMES, DEFLATE, TIME, DATE] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, csize, usize_] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&packed);
        // Central directory header (4.3.12): made by Unix (3), so the mode in the high half of
        // the external attributes is kept by unzip.
        let mode: u32 = if e.executable { 0o100_755 } else { 0o100_644 };
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        for v in [(3 << 8) | VERSION, VERSION, UTF8_NAMES, DEFLATE, TIME, DATE] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, csize, usize_] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        // Name length, extra length, comment length, disk number, internal attributes.
        for v in [name_len, 0, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let count = u16_of(entries.len(), "entry count")?;
    let cd_offset = u32_of(out.len(), "offset")?;
    let cd_size = u32_of(central.len(), "central directory size")?;
    out.extend_from_slice(&central);
    // End of central directory record (4.3.16).
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    for v in [0u16, 0, count, count] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The directory of the one `epaint_default_fonts` in the dependency graph.
fn font_dir(meta: &Value) -> Result<PathBuf, String> {
    let found: Vec<&str> = meta["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?
        .iter()
        .filter(|p| p["name"] == "epaint_default_fonts")
        .filter_map(|p| p["manifest_path"].as_str())
        .collect();
    match found.as_slice() {
        [one] => Path::new(one)
            .parent()
            .map(|d| d.join("fonts"))
            .ok_or_else(|| format!("{one}: no directory")),
        [] => Err("cargo metadata: epaint_default_fonts is not in the graph".to_owned()),
        more => Err(format!(
            "cargo metadata: {} versions of epaint_default_fonts; ATTRIBUTION.md names one",
            more.len()
        )),
    }
}

/// The workspace version (that of `pathcraft-cli`).
fn version(meta: &Value) -> Result<String, String> {
    meta["packages"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| p["name"] == "pathcraft-cli"))
        .and_then(|p| p["version"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "cargo metadata: no version of pathcraft-cli".to_owned())
}

/// The host's target triple, from `rustc -vV`.
fn host_triple(root: &Path) -> Result<String, String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut cmd = Command::new(rustc);
    cmd.arg("-vV");
    let text = super::output(root, cmd)?;
    text.lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(|h| h.trim().to_owned())
        .ok_or_else(|| "rustc -vV names no host".to_owned())
}

/// Runs the packed CLI from an empty directory with no `PATHCRAFT_*` variable and an empty
/// configuration directory: it must name its version and list the built-in machines.
fn smoke_test(cli: &Path, scratch: &Path, version: &str) -> Result<(), String> {
    let empty = scratch.join("empty");
    let config = scratch.join("config");
    for d in [&empty, &config] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let run = |args: &[&str]| -> Result<String, String> {
        let mut cmd = Command::new(cli);
        cmd.args(args).current_dir(&empty);
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().starts_with("PATHCRAFT_") {
                cmd.env_remove(k);
            }
        }
        cmd.env("PATHCRAFT_CONFIG_DIR", &config);
        let shown = format!("{} {}", cli.display(), args.join(" "));
        let out = cmd
            .output()
            .map_err(|e| format!("cannot run {shown}: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{shown} failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        String::from_utf8(out.stdout).map_err(|e| format!("{shown}: output is not UTF-8: {e}"))
    };
    let shown = run(&["--version"])?;
    if shown.trim() != format!("pathcraft-cli {version}") {
        return Err(format!("--version printed {shown:?}"));
    }
    let list: Value = serde_json::from_str(&run(&["call", "machine.list"])?)
        .map_err(|e| format!("machine.list: not JSON: {e}"))?;
    let built_in = list["value"]
        .as_array()
        .map(|ms| {
            ms.iter()
                .filter(|m| {
                    m["source"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("builtin:"))
                })
                .count()
        })
        .unwrap_or(0);
    if built_in == 0 {
        return Err(format!("the packed CLI lists no built-in machine: {list}"));
    }
    println!(
        "dist: the packed pathcraft-cli {version} lists {built_in} built-in machines from an empty directory"
    );
    Ok(())
}

pub fn run(root: &Path, meta: &Value) -> Result<(), String> {
    let mut cmd = super::cargo();
    cmd.args(["build", "--release", "--locked"]);
    for b in BINARIES {
        cmd.args(["--package", b]);
    }
    super::run(root, cmd)?;
    let target = meta["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or("cargo metadata: no target_directory")?;
    let version = version(meta)?;
    let host = host_triple(root)?;
    let folder = format!("pathcraft-{version}-{host}");
    let mut entries = Vec::new();
    for b in BINARIES {
        let file = format!("{b}{}", std::env::consts::EXE_SUFFIX);
        entries.push(Entry {
            name: format!("{folder}/{file}"),
            bytes: read(&target.join("release").join(&file))?,
            executable: true,
        });
    }
    for l in LICENCES {
        entries.push(Entry {
            name: format!("{folder}/{l}"),
            bytes: read(&root.join(l))?,
            executable: false,
        });
    }
    let fonts = font_dir(meta)?;
    for l in FONT_LICENCES {
        entries.push(Entry {
            name: format!("{folder}/licences/egui-fonts/{l}"),
            bytes: read(&fonts.join(l))?,
            executable: false,
        });
    }
    // The CLI as packed, run from a copy outside the workspace.
    let dist = target.join("dist");
    let scratch = dist.join(format!("{folder}.check"));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let cli_name = format!("pathcraft-cli{}", std::env::consts::EXE_SUFFIX);
    let cli = scratch.join(&cli_name);
    let packed = entries
        .iter()
        .find(|e| e.name.ends_with(&format!("/{cli_name}")))
        .ok_or("dist: no pathcraft-cli")?;
    std::fs::write(&cli, &packed.bytes).map_err(|e| format!("{}: {e}", cli.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", cli.display()))?;
    }
    smoke_test(&cli, &scratch, &version)?;
    let _ = std::fs::remove_dir_all(&scratch);
    let bytes = zip(&entries)?;
    let out = dist.join(format!("{folder}.zip"));
    std::fs::write(&out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "dist: {} ({} bytes, {} files, SHA-256 {})",
        out.display(),
        bytes.len(),
        entries.len(),
        super::sha256::hex(&bytes)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    fn u16_at(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Reads a zip back from its central directory: (name, mode, bytes) per entry.
    fn unzip(z: &[u8]) -> Vec<(String, u32, Vec<u8>)> {
        let eocd = z.len() - 22;
        assert_eq!(u32_at(z, eocd), 0x0605_4b50);
        let count = u16_at(z, eocd + 10);
        let mut at = u32_at(z, eocd + 16) as usize;
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(u32_at(z, at), 0x0201_4b50);
            assert_eq!(u16_at(z, at + 10), 8, "deflate");
            let crc = u32_at(z, at + 16);
            let csize = u32_at(z, at + 20) as usize;
            let size = u32_at(z, at + 24) as usize;
            let name_len = u16_at(z, at + 28);
            let mode = u32_at(z, at + 38) >> 16;
            let local = u32_at(z, at + 42) as usize;
            let name = String::from_utf8(z[at + 46..at + 46 + name_len].to_vec()).unwrap();
            assert_eq!(u32_at(z, local), 0x0403_4b50);
            assert_eq!(u16_at(z, local + 26), name_len);
            let data = local + 30 + name_len;
            let mut bytes = Vec::new();
            flate2::read::DeflateDecoder::new(&z[data..data + csize])
                .read_to_end(&mut bytes)
                .unwrap();
            assert_eq!(bytes.len(), size);
            let mut c = flate2::Crc::new();
            c.update(&bytes);
            assert_eq!(c.sum(), crc, "{name}");
            out.push((name, mode, bytes));
            at += 46 + name_len;
        }
        assert_eq!(at, eocd);
        out
    }

    #[test]
    fn the_zip_reads_back_with_modes_and_is_reproducible() {
        let big: Vec<u8> = (0..100_000u32)
            .flat_map(|i| (i % 251).to_le_bytes())
            .collect();
        let entries = vec![
            Entry {
                name: "p/pathcraft-cli".into(),
                bytes: big.clone(),
                executable: true,
            },
            Entry {
                name: "p/licences/Ünïcode.txt".into(),
                bytes: b"text\n".to_vec(),
                executable: false,
            },
            Entry {
                name: "p/empty".into(),
                bytes: Vec::new(),
                executable: false,
            },
        ];
        let z = zip(&entries).unwrap();
        assert!(z.len() < big.len() / 2, "compressed: {}", z.len());
        assert_eq!(zip(&entries).unwrap(), z);
        let back = unzip(&z);
        assert_eq!(back.len(), 3);
        assert_eq!(back[0], ("p/pathcraft-cli".into(), 0o100_755, big));
        assert_eq!(
            back[1],
            (
                "p/licences/Ünïcode.txt".into(),
                0o100_644,
                b"text\n".to_vec()
            )
        );
        assert_eq!(back[2], ("p/empty".into(), 0o100_644, Vec::new()));
        assert_eq!(zip(&[]).unwrap().len(), 22);
    }

    #[test]
    fn a_name_too_long_for_the_format_is_an_error() {
        let e = Entry {
            name: "x".repeat(70_000),
            bytes: Vec::new(),
            executable: false,
        };
        assert!(zip(&[e]).unwrap_err().contains("name length"));
    }
}
