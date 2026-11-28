//! What a built package holds, read back for `cargo xtask package`'s checks: the file names of a
//! `.deb` (and the bytes of one of them, to run the packed CLI), of an extracted AppImage, and of
//! the NSIS setup (the `File` instructions of the script cargo-packager rendered).
//!
//! Source: deb(5) and deb-split(5) of dpkg 1.22 (a `.deb` is an `ar` archive of
//! `debian-binary`, `control.tar.*` and `data.tar.*`); the common `ar` format (the
//! `!<arch>\n` magic, 60-byte member headers with the size in decimal, members padded to an even
//! offset); POSIX.1-2017 `pax`, "ustar Interchange Format" (512-byte headers: name, size in
//! octal, type flag, prefix), with GNU tar's `L` long-name records and pax `x` records for longer
//! names; RFC 1952 (gzip), through flate2.

use std::io::Read as _;
use std::ops::Range;
use std::path::Path;

/// The most bytes a package member is unpacked to: far above PathCraft's packages, low enough
/// that a broken archive cannot exhaust memory.
const MAX_UNPACKED: u64 = 4 << 30;

/// The members of an `ar` archive: (name, bytes).
pub fn ar_members(b: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    let mut rest = b
        .strip_prefix(b"!<arch>\n".as_slice())
        .ok_or("ar: no `!<arch>` magic")?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let head = rest.get(..60).ok_or("ar: a member header is cut off")?;
        if head.get(58..60) != Some(b"`\n".as_slice()) {
            return Err("ar: a member header does not end in \"`\\n\"".to_owned());
        }
        let field = |r: Range<usize>| {
            head.get(r)
                .map(|f| String::from_utf8_lossy(f).trim().to_owned())
                .unwrap_or_default()
        };
        let name = field(0..16).trim_end_matches('/').to_owned();
        let size: usize = field(48..58)
            .parse()
            .map_err(|_| format!("ar: member {name}: the size is not a number"))?;
        let end = 60usize
            .checked_add(size)
            .filter(|e| *e <= rest.len())
            .ok_or_else(|| format!("ar: member {name} is cut off"))?;
        out.push((name, rest.get(60..end).unwrap_or_default()));
        let next = (end + (end % 2)).min(rest.len());
        rest = rest.get(next..).unwrap_or_default();
    }
    Ok(out)
}

/// One entry of a tar archive.
#[derive(Debug, PartialEq)]
pub struct TarEntry {
    pub name: String,
    pub is_file: bool,
    /// Where its bytes are in the archive.
    pub data: Range<usize>,
}

fn octal(f: &[u8]) -> Result<usize, String> {
    let t = String::from_utf8_lossy(f);
    let t = t.trim_matches(|c: char| c == '\0' || c == ' ');
    if t.is_empty() {
        return Ok(0);
    }
    usize::from_str_radix(t, 8).map_err(|_| format!("tar: {t:?} is not an octal number"))
}

fn text(f: &[u8]) -> String {
    let end = f.iter().position(|&c| c == 0).unwrap_or(f.len());
    String::from_utf8_lossy(f.get(..end).unwrap_or_default()).into_owned()
}

/// The entries of a tar archive, with names as stored but without a leading `./`.
pub fn tar_entries(b: &[u8]) -> Result<Vec<TarEntry>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    let mut long_name: Option<String> = None;
    while let Some(h) = b.get(at..at + 512) {
        if h.iter().all(|&c| c == 0) {
            break; // end of archive
        }
        let size = octal(h.get(124..136).unwrap_or_default())?;
        let kind = h.get(156).copied().unwrap_or(0);
        let start = at + 512;
        let end = start
            .checked_add(size)
            .filter(|e| *e <= b.len())
            .ok_or("tar: an entry is cut off")?;
        let data = b.get(start..end).unwrap_or_default();
        match kind {
            b'L' => long_name = Some(text(data)),
            b'x' => {
                // pax records: "<len> key=value\n"
                for rec in String::from_utf8_lossy(data).lines() {
                    if let Some((_, kv)) = rec.split_once(' ')
                        && let Some(path) = kv.strip_prefix("path=")
                    {
                        long_name = Some(path.to_owned());
                    }
                }
            }
            b'g' => {}
            _ => {
                let name = match long_name.take() {
                    Some(n) => n,
                    None => {
                        let base = text(h.get(0..100).unwrap_or_default());
                        let prefix = if h.get(257..262) == Some(b"ustar".as_slice()) {
                            text(h.get(345..500).unwrap_or_default())
                        } else {
                            String::new()
                        };
                        if prefix.is_empty() {
                            base
                        } else {
                            format!("{prefix}/{base}")
                        }
                    }
                };
                let name = name.strip_prefix("./").unwrap_or(&name).to_owned();
                out.push(TarEntry {
                    name,
                    is_file: kind == b'0' || kind == 0,
                    data: start..end,
                });
            }
        }
        at = start + size.div_ceil(512) * 512;
    }
    Ok(out)
}

/// The data archive of a `.deb`, unpacked (`data.tar.gz`, `data.tar` are read; another
/// compression is an error naming it).
pub fn deb_data(deb: &[u8]) -> Result<Vec<u8>, String> {
    let members = ar_members(deb)?;
    let (name, bytes) = members
        .iter()
        .find(|(n, _)| n.starts_with("data.tar"))
        .ok_or("deb: no data.tar member")?;
    match name.as_str() {
        "data.tar" => Ok(bytes.to_vec()),
        "data.tar.gz" => {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(*bytes)
                .take(MAX_UNPACKED)
                .read_to_end(&mut out)
                .map_err(|e| format!("deb: data.tar.gz: {e}"))?;
            Ok(out)
        }
        other => Err(format!(
            "deb: {other}: a compression this check does not read"
        )),
    }
}

/// The control file of a `.deb` (`control.tar.gz` or `control.tar`), as text.
pub fn deb_control(deb: &[u8]) -> Result<String, String> {
    let members = ar_members(deb)?;
    let (name, bytes) = members
        .iter()
        .find(|(n, _)| n.starts_with("control.tar"))
        .ok_or("deb: no control.tar member")?;
    let tar = match name.as_str() {
        "control.tar" => bytes.to_vec(),
        "control.tar.gz" => {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(*bytes)
                .take(MAX_UNPACKED)
                .read_to_end(&mut out)
                .map_err(|e| format!("deb: control.tar.gz: {e}"))?;
            out
        }
        other => {
            return Err(format!(
                "deb: {other}: a compression this check does not read"
            ));
        }
    };
    let entries = tar_entries(&tar)?;
    let control = entries
        .iter()
        .find(|e| e.name == "control")
        .ok_or("deb: no control file")?;
    Ok(String::from_utf8_lossy(tar.get(control.data.clone()).unwrap_or_default()).into_owned())
}

/// The files the NSIS script installs: the `/oname=` target of each `File` instruction, with
/// `\` as `/`. The script is UTF-16LE with a byte order mark, as cargo-packager writes it.
pub fn nsis_files(script: &[u8]) -> Result<Vec<String>, String> {
    let body = script
        .strip_prefix(&[0xFF, 0xFE][..])
        .ok_or("nsis: the script is not UTF-16LE with a byte order mark")?;
    let units: Vec<u16> = body
        .chunks(2)
        .map(|c| {
            u16::from_le_bytes([
                c.first().copied().unwrap_or(0),
                c.get(1).copied().unwrap_or(0),
            ])
        })
        .collect();
    let text = String::from_utf16(&units).map_err(|e| format!("nsis: {e}"))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("File ")
            && let Some(after) = rest.trim_start().strip_prefix("\"/oname=")
            && let Some((target, _)) = after.split_once('"')
        {
            out.push(target.replace('\\', "/"));
        }
    }
    Ok(out)
}

/// Every file under `dir`, as a path relative to it with `/` between names; symbolic links are
/// listed, not followed.
pub fn walk(dir: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut todo = vec![(dir.to_path_buf(), String::new())];
    // Bounded: a package of PathCraft holds a few dozen files.
    let mut budget = 100_000usize;
    while let Some((d, rel)) = todo.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            budget = budget
                .checked_sub(1)
                .ok_or("walk: more than 100000 entries")?;
            let e = e.map_err(|e| format!("{}: {e}", d.display()))?;
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let kind = e.file_type().map_err(|err| format!("{path}: {err}"))?;
            if kind.is_dir() {
                todo.push((e.path(), path));
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The newest glibc symbol version an ELF executable needs (its `GLIBC_2.n` version names),
/// for the `.deb`'s dependency on `libc6`.
pub fn glibc_needed(elf: &[u8]) -> Option<(u32, u32)> {
    let mut best: Option<(u32, u32)> = None;
    let pat = b"GLIBC_2.";
    let mut i = 0;
    while let Some(pos) = elf.get(i..)?.windows(pat.len()).position(|w| w == pat) {
        let start = i + pos + pat.len();
        let digits: String = elf
            .get(start..)?
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .map(|&c| char::from(c))
            .collect();
        if let Ok(minor) = digits.parse::<u32>() {
            best = best.max(Some((2, minor)));
        }
        i = start;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn tar_header(name: &str, size: usize, kind: u8) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        let s = format!("{size:011o}\0");
        h[124..136].copy_from_slice(s.as_bytes());
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h
    }

    fn tar(entries: &[(&str, &[u8], u8)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, data, kind) in entries {
            out.extend(tar_header(name, data.len(), *kind));
            out.extend_from_slice(data);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, data) in members {
            out.extend(
                format!(
                    "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    0,
                    0,
                    0,
                    100644,
                    data.len()
                )
                .bytes(),
            );
            out.extend_from_slice(data);
            if out.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn a_deb_reads_back_with_long_names_and_its_control() {
        let long = format!("./usr/lib/pathcraft/licences/{}.txt", "x".repeat(120));
        let data = tar(&[
            ("./usr/", b"", b'5'),
            ("././@LongLink", format!("{long}\0").as_bytes(), b'L'),
            ("./usr/lib/pathcraft/licences/xxx", b"long", b'0'),
            ("./usr/bin/pathcraft-cli", b"\x7fELF cli", b'0'),
        ]);
        let control = tar(&[("./control", b"Package: pathcraft\nVersion: 1.0\n", b'0')]);
        let deb = ar(&[
            ("debian-binary", b"2.0\n"),
            ("control.tar.gz", &gz(&control)),
            ("data.tar.gz", &gz(&data)),
        ]);
        let members = ar_members(&deb).unwrap();
        let names: Vec<&str> = members.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["debian-binary", "control.tar.gz", "data.tar.gz"]);
        let unpacked = deb_data(&deb).unwrap();
        let entries = tar_entries(&unpacked).unwrap();
        let files: Vec<&str> = entries
            .iter()
            .filter(|e| e.is_file)
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(files, [&long[2..], "usr/bin/pathcraft-cli"]);
        assert_eq!(&unpacked[entries[2].data.clone()], b"\x7fELF cli");
        assert!(deb_control(&deb).unwrap().contains("Package: pathcraft"));
    }

    #[test]
    fn broken_archives_are_errors_not_panics() {
        assert!(ar_members(b"not an archive").is_err());
        let mut cut = ar(&[("data.tar.gz", b"0123456789")]);
        cut.truncate(cut.len() - 4);
        assert!(ar_members(&cut).unwrap_err().contains("cut off"));
        let mut bad = tar(&[("a", b"abc", b'0')]);
        bad[124..136].copy_from_slice(b"99999999999\0");
        assert!(tar_entries(&bad).is_err());
        assert!(
            deb_data(&ar(&[("data.tar.zst", b"")]))
                .unwrap_err()
                .contains("zst")
        );
        assert!(deb_data(&ar(&[("data.tar.gz", b"no gzip")])).is_err());
    }

    #[test]
    fn nsis_file_targets_come_from_the_rendered_script() {
        let script = "Section\r\n  File \"/oname=pathcraft.exe\" \"/b/pathcraft.exe\"\r\n  \
                      File \"/oname=licences\\egui-fonts\\OFL.txt\" \"/s/OFL.txt\"\r\n  \
                      CreateDirectory \"$INSTDIR\\licences\"\r\nSectionEnd\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for u in script.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(
            nsis_files(&bytes).unwrap(),
            ["pathcraft.exe", "licences/egui-fonts/OFL.txt"]
        );
        assert!(nsis_files(script.as_bytes()).is_err());
    }

    #[test]
    fn the_newest_glibc_version_is_found() {
        let elf = b"\0GLIBC_2.2.5\0GLIBC_2.34\0GLIBC_PRIVATE\0GLIBC_2.39\0GLIBC_2.4\0";
        assert_eq!(glibc_needed(elf), Some((2, 39)));
        assert_eq!(glibc_needed(b"no versions"), None);
    }
}
