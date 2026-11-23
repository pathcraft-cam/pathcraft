//! Reproducible packages (M5.30): with `SOURCE_DATE_EPOCH` set, two builds of the same
//! executables give the same `.deb` and the same NSIS setup, byte for byte.
//!
//! - **The `.deb`** as cargo-packager writes it differs between builds in three ways: every tar
//!   entry and `ar` member carries its file's modification time (the build time), the `ar`
//!   members carry the builder's user and group ids, and the entries of both tar archives and the
//!   lines of `md5sums` come in the order the file system lists the staging directory. [`deb`]
//!   rewrites the package: every time is the epoch, the `ar` members belong to 0:0 with mode
//!   100644, the tar entries are sorted by name (a directory before what it holds), the lines of
//!   `md5sums` by path, and both archives are compressed again with an empty gzip header. No
//!   file's bytes, name or mode change.
//! - **The NSIS setup** stores the modification time of each file it installs. [`settle_times`]
//!   sets it to the epoch on the staged files and on a copy of the executables.
//!
//! Source: the SOURCE_DATE_EPOCH specification of reproducible-builds.org (version 1.1: a decimal
//! number of seconds since the Unix epoch, to be used in place of the build time); deb(5) of
//! dpkg 1.22; the common `ar` format (60-byte member headers: name 16, time 12, user id 6, group
//! id 6, mode 8 in octal, size 10, the two bytes "`\n"; members padded to an even offset);
//! POSIX.1-2017 `pax`, "ustar Interchange Format" (512-byte headers: mtime in octal at 136, the
//! checksum at 148 as the sum of the header's bytes with the checksum field read as spaces), with
//! GNU tar's `L` long-name records; RFC 1952 (gzip: MTIME 0 means no time stamp), through flate2.

use super::listing;
use std::io::Read as _;
use std::io::Write as _;
use std::path::Path;
use std::time::Duration;
use std::time::SystemTime;

/// The most bytes a package member is unpacked to (as [`listing`] caps it).
const MAX_UNPACKED: u64 = 4 << 30;

/// The largest time an 11-digit octal tar field holds.
const MAX_EPOCH: u64 = (1 << 33) - 1;

/// `SOURCE_DATE_EPOCH` as given: `None` when unset, an error when it is not a number of seconds
/// a tar header can hold.
pub fn source_date_epoch(value: Option<&str>) -> Result<Option<u64>, String> {
    let Some(v) = value else { return Ok(None) };
    match v.parse::<u64>() {
        Ok(n) if n <= MAX_EPOCH => Ok(Some(n)),
        _ => Err(format!(
            "SOURCE_DATE_EPOCH is {v:?}: it must be a number of seconds since 1970, at most \
             {MAX_EPOCH}"
        )),
    }
}

/// One entry of a tar archive with the `L` record in front of it, if any: its blocks as they are
/// in the archive.
struct Record {
    name: String,
    blocks: Vec<u8>,
    /// Where the entry's own data starts in `blocks`, and its length.
    data: (usize, usize),
}

fn octal(f: &[u8]) -> Result<usize, String> {
    let t = String::from_utf8_lossy(f);
    let t = t.trim_matches(|c: char| c == '\0' || c == ' ');
    if t.is_empty() {
        return Ok(0);
    }
    usize::from_str_radix(t, 8).map_err(|_| format!("tar: {t:?} is not an octal number"))
}

/// Writes `text` into the header field at `at`; a text of another length is an error.
fn put(h: &mut [u8], at: usize, text: &str) -> Result<(), String> {
    match h.get_mut(at..at.saturating_add(text.len())) {
        Some(f) if text.len() == 12 || text.len() == 8 => {
            f.copy_from_slice(text.as_bytes());
            Ok(())
        }
        _ => Err("tar: a header field does not fit".to_owned()),
    }
}

/// Sets the time of a 512-byte header to `epoch` and writes its checksum again.
fn stamp_header(h: &mut [u8], epoch: u64) -> Result<(), String> {
    if h.len() != 512 || epoch > MAX_EPOCH {
        return Err("tar: a header is cut off, or the time does not fit".to_owned());
    }
    put(h, 136, &format!("{epoch:011o}\0"))?;
    put(h, 148, "        ")?;
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    put(h, 148, &format!("{sum:06o}\0 "))
}

/// The records of a tar archive, every header stamped with `epoch`. A pax record (`x`, `g`) is an
/// error: it may carry times of its own, and cargo-packager writes none.
fn records(tar: &[u8], epoch: u64) -> Result<Vec<Record>, String> {
    let names = listing::tar_entries(tar)?;
    let mut out: Vec<Record> = Vec::new();
    let mut blocks: Vec<u8> = Vec::new();
    let mut at = 0usize;
    while let Some(h) = tar.get(at..at.saturating_add(512)) {
        if h.iter().all(|&c| c == 0) {
            break;
        }
        let size = octal(h.get(124..136).unwrap_or_default())?;
        let kind = h.get(156).copied().unwrap_or(0);
        let padded = size
            .checked_next_multiple_of(512)
            .ok_or("tar: an entry's size is out of range")?;
        let end = at
            .checked_add(512)
            .and_then(|s| s.checked_add(padded))
            .filter(|e| *e <= tar.len())
            .ok_or("tar: an entry is cut off")?;
        let start = blocks.len();
        blocks.extend_from_slice(tar.get(at..end).unwrap_or_default());
        stamp_header(
            blocks
                .get_mut(start..start.saturating_add(512))
                .unwrap_or_default(),
            epoch,
        )?;
        match kind {
            b'L' => {}
            b'x' | b'g' => {
                return Err("tar: a pax record, which this rewrite does not stamp".to_owned());
            }
            _ => {
                let name = names
                    .get(out.len())
                    .map(|e| e.name.clone())
                    .ok_or("tar: more entries than names")?;
                out.push(Record {
                    name,
                    data: (start + 512, size),
                    blocks: std::mem::take(&mut blocks),
                });
            }
        }
        at = end;
    }
    if !blocks.is_empty() || out.len() != names.len() {
        return Err("tar: the archive ends inside an entry".to_owned());
    }
    Ok(out)
}

/// `md5sums` with its lines (`<hash>  <path>`) sorted by path.
fn sorted_md5sums(text: &[u8]) -> Vec<u8> {
    let mut lines: Vec<&[u8]> = text
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .collect();
    lines.sort_by_key(|l| l.get(34..).unwrap_or_default());
    let mut out = Vec::with_capacity(text.len());
    for l in lines {
        out.extend_from_slice(l);
        out.push(b'\n');
    }
    out
}

/// A tar archive with every time set to `epoch` and its entries sorted by name; the lines of an
/// entry named `md5sums` are sorted by path.
fn tar(tar: &[u8], epoch: u64) -> Result<Vec<u8>, String> {
    let mut recs = records(tar, epoch)?;
    recs.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = Vec::with_capacity(tar.len());
    for mut r in recs {
        if r.name == "md5sums" {
            let (start, len) = r.data;
            let range = start..start.saturating_add(len);
            let sorted = sorted_md5sums(r.blocks.get(range.clone()).unwrap_or_default());
            match r.blocks.get_mut(range) {
                // A file that does not end in a newline would change its length: left as it is.
                Some(d) if d.len() == sorted.len() => d.copy_from_slice(&sorted),
                _ => {}
            }
        }
        out.extend_from_slice(&r.blocks);
    }
    out.extend_from_slice(&[0u8; 1024]);
    Ok(out)
}

fn gunzip(name: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(MAX_UNPACKED)
        .read_to_end(&mut out)
        .map_err(|e| format!("deb: {name}: {e}"))?;
    Ok(out)
}

/// gzip with no time stamp, no file name and a fixed operating-system byte.
fn gzip(name: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = flate2::GzBuilder::new()
        .mtime(0)
        .operating_system(3)
        .write(Vec::new(), flate2::Compression::best());
    enc.write_all(bytes)
        .map_err(|e| format!("deb: {name}: {e}"))?;
    enc.finish().map_err(|e| format!("deb: {name}: {e}"))
}

/// The `.deb` rewritten so that it depends only on its files and on `epoch` (module note). A
/// member this rewrite does not know (another compression, a fourth member) is an error.
pub fn deb(deb: &[u8], epoch: u64) -> Result<Vec<u8>, String> {
    let mut out = b"!<arch>\n".to_vec();
    for (name, bytes) in listing::ar_members(deb)? {
        let member = match name.as_str() {
            "debian-binary" => bytes.to_vec(),
            "control.tar.gz" | "data.tar.gz" => gzip(&name, &tar(&gunzip(&name, bytes)?, epoch)?)?,
            other => {
                return Err(format!(
                    "deb: member {other}: not one this rewrite knows (debian-binary, \
                     control.tar.gz, data.tar.gz)"
                ));
            }
        };
        out.extend_from_slice(
            format!(
                "{name:<16}{epoch:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                0,
                0,
                "100644",
                member.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&member);
        if member.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// Sets the modification time of every file under `dir` to `epoch` (directories keep theirs: no
/// package stores it once the `.deb` is rewritten).
pub fn settle_times(dir: &Path, epoch: u64) -> Result<(), String> {
    let time = SystemTime::UNIX_EPOCH
        .checked_add(Duration::from_secs(epoch))
        .ok_or("SOURCE_DATE_EPOCH is out of range for this system")?;
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0usize;
    while let Some(p) = stack.pop() {
        seen += 1;
        if seen > 100_000 {
            return Err(format!("{}: more than 100000 entries", dir.display()));
        }
        let err = |e: std::io::Error| format!("{}: {e}", p.display());
        let meta = std::fs::symlink_metadata(&p).map_err(err)?;
        if meta.is_dir() {
            for e in std::fs::read_dir(&p).map_err(err)? {
                stack.push(e.map_err(err)?.path());
            }
        } else if meta.is_file() {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&p)
                .and_then(|f| f.set_modified(time))
                .map_err(err)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_header(name: &str, kind: u8, size: usize, mtime: u64) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..108].copy_from_slice(b"0000644\0");
        h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        h[156] = kind;
        h[257..265].copy_from_slice(b"ustar  \0");
        stamp_header(&mut h, mtime).unwrap();
        h
    }

    fn tar_of(entries: &[(&str, u8, &[u8])], mtime: u64) -> Vec<u8> {
        let mut t = Vec::new();
        for (name, kind, data) in entries {
            if name.len() > 100 {
                let mut long = name.as_bytes().to_vec();
                long.push(0);
                t.extend(tar_header("././@LongLink", b'L', long.len(), 0));
                t.extend_from_slice(&long);
                t.resize(t.len().next_multiple_of(512), 0);
                t.extend(tar_header(&name[..100], *kind, data.len(), mtime));
            } else {
                t.extend(tar_header(name, *kind, data.len(), mtime));
            }
            t.extend_from_slice(data);
            t.resize(t.len().next_multiple_of(512), 0);
        }
        t.extend_from_slice(&[0u8; 1024]);
        t
    }

    fn ar_of(members: &[(&str, Vec<u8>)], mtime: u64, uid: u32) -> Vec<u8> {
        let mut a = b"!<arch>\n".to_vec();
        for (name, bytes) in members {
            a.extend_from_slice(
                format!(
                    "{name:<16}{mtime:<12}{uid:<6}{uid:<6}{:<8}{:<10}`\n",
                    "100664",
                    bytes.len()
                )
                .as_bytes(),
            );
            a.extend_from_slice(bytes);
            if bytes.len() % 2 == 1 {
                a.push(b'\n');
            }
        }
        a
    }

    fn gz(bytes: &[u8], mtime: u32) -> Vec<u8> {
        let mut e = flate2::GzBuilder::new()
            .mtime(mtime)
            .write(Vec::new(), flate2::Compression::fast());
        e.write_all(bytes).unwrap();
        e.finish().unwrap()
    }

    /// A `.deb` as one builder writes it: the order of the entries, the times and the owner of
    /// the members are the builder's.
    fn deb_of(reversed: bool, mtime: u64, uid: u32) -> Vec<u8> {
        let long = format!("usr/share/{}/file", "d".repeat(120));
        let h1 = "0123456789abcdef0123456789abcdef";
        let h2 = "fedcba9876543210fedcba9876543210";
        let mut data: Vec<(&str, u8, &[u8])> = vec![
            ("usr/", b'5', b""),
            ("usr/bin/", b'5', b""),
            ("usr/bin/pathcraft", b'0', b"\x7fELF app"),
            ("usr/bin/pathcraft-cli", b'0', b"\x7fELF cli"),
            (&long, b'0', b"long"),
        ];
        let mut sums = vec![
            format!("{h1}  usr/bin/pathcraft\n"),
            format!("{h2}  usr/bin/pathcraft-cli\n"),
        ];
        if reversed {
            data.reverse();
            sums.reverse();
        }
        let sums = sums.concat();
        let mut control: Vec<(&str, u8, &[u8])> = vec![
            ("control", b'0', b"Package: pathcraft\n"),
            ("md5sums", b'0', sums.as_bytes()),
        ];
        if reversed {
            control.reverse();
        }
        ar_of(
            &[
                ("debian-binary", b"2.0\n".to_vec()),
                ("control.tar.gz", gz(&tar_of(&control, mtime), 7)),
                ("data.tar.gz", gz(&tar_of(&data, mtime), 9)),
            ],
            mtime,
            uid,
        )
    }

    #[test]
    fn two_builders_debs_become_the_same_bytes() {
        let a = deb_of(false, 1_800_000_000, 1000);
        let b = deb_of(true, 1_800_000_777, 1001);
        assert_ne!(a, b);
        let epoch = 1_700_000_000;
        let (sa, sb) = (deb(&a, epoch).unwrap(), deb(&b, epoch).unwrap());
        assert_eq!(sa, sb);
        // Stamping is idempotent, and another epoch gives another package.
        assert_eq!(deb(&sa, epoch).unwrap(), sa);
        assert_ne!(deb(&a, epoch + 1).unwrap(), sa);

        // Nothing is lost: the same files with the same bytes, a directory before its files.
        let data = listing::deb_data(&sa).unwrap();
        let entries = listing::tar_entries(&data).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        let long = format!("usr/share/{}/file", "d".repeat(120));
        assert_eq!(
            names,
            [
                "usr/",
                "usr/bin/",
                "usr/bin/pathcraft",
                "usr/bin/pathcraft-cli",
                &long
            ]
        );
        assert_eq!(&data[entries[3].data.clone()], b"\x7fELF cli");
        assert_eq!(&data[entries[4].data.clone()], b"long");
        assert_eq!(listing::deb_control(&sa).unwrap(), "Package: pathcraft\n");
        // Every time in the package is the epoch.
        let stamp = format!("{epoch:011o}");
        for e in &entries {
            let header = e.data.start - 512;
            assert_eq!(&data[header + 136..header + 147], stamp.as_bytes());
        }
        let members = listing::ar_members(&sa).unwrap();
        assert_eq!(members.len(), 3);
        for (i, (_, bytes)) in members.iter().enumerate() {
            let at = sa.windows(bytes.len()).position(|w| w == *bytes).unwrap() - 60;
            let head = String::from_utf8_lossy(&sa[at..at + 60]).into_owned();
            assert_eq!(&head[16..48], "1700000000  0     0     100644  ", "{i}");
            if i > 0 {
                // gzip: no time stamp (RFC 1952, MTIME at 4).
                assert_eq!(&bytes[4..8], [0, 0, 0, 0]);
            }
        }
        // md5sums in path order.
        let control = gunzip("c", members[1].1).unwrap();
        let sums = listing::tar_entries(&control).unwrap();
        assert_eq!(sums[1].name, "md5sums");
        let text = String::from_utf8_lossy(&control[sums[1].data.clone()]).into_owned();
        let paths: Vec<&str> = text.lines().map(|l| &l[34..]).collect();
        assert_eq!(paths, ["usr/bin/pathcraft", "usr/bin/pathcraft-cli"]);
    }

    /// The checksum of a header as tar readers work it out.
    fn checksum_holds(h: &[u8]) -> bool {
        let sum: u32 = h
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u32::from(b)
                }
            })
            .sum();
        octal(&h[148..156]).unwrap() == sum as usize
    }

    /// Regression: the checksum was summed over the header and the entry's data, which
    /// panicked on the first real package (a sum of more than six octal digits) and would
    /// have written a wrong checksum for a small one.
    #[test]
    fn an_entry_with_much_data_keeps_a_valid_header() {
        let big = vec![0xffu8; 200_000];
        let long = "n".repeat(150);
        let t = tar_of(&[(&long, b'0', &big), ("a", b'0', b"x")], 5);
        let out = tar(&t, 1_700_000_000).unwrap();
        let entries = listing::tar_entries(&out).unwrap();
        assert_eq!(entries[0].name, "a");
        assert_eq!(entries[1].name, long);
        assert_eq!(&out[entries[1].data.clone()], &big[..]);
        let mut at = 0;
        let mut headers = 0;
        while out[at..at + 512].iter().any(|&b| b != 0) {
            assert!(checksum_holds(&out[at..at + 512]), "header at {at}");
            headers += 1;
            at += 512
                + octal(&out[at + 124..at + 136])
                    .unwrap()
                    .next_multiple_of(512);
        }
        assert_eq!(headers, 3, "two entries and one long-name record");
        assert!(stamp_header(&mut [0u8; 600], 1).is_err());
        assert!(stamp_header(&mut [0u8; 512], MAX_EPOCH + 1).is_err());
    }

    #[test]
    fn what_the_rewrite_does_not_know_is_an_error_not_a_panic() {
        let tar_gz = gz(&tar_of(&[("a", b'0', b"x")], 5), 0);
        let odd = ar_of(&[("data.tar.xz", tar_gz.clone())], 1, 1);
        assert!(deb(&odd, 1).unwrap_err().contains("data.tar.xz"));
        let pax = gz(&tar_of(&[("p", b'x', b"11 mtime=1\n")], 5), 0);
        assert!(
            deb(&ar_of(&[("data.tar.gz", pax)], 1, 1), 1)
                .unwrap_err()
                .contains("pax")
        );
        // Cut off, not gzip, not ar, a size that overflows.
        let whole = ar_of(&[("data.tar.gz", tar_gz)], 1, 1);
        for cut in [9, 40, 70, whole.len() - 3] {
            assert!(deb(&whole[..cut], 1).is_err(), "{cut}");
        }
        assert!(deb(b"PK\x03\x04", 1).is_err());
        assert!(deb(&ar_of(&[("data.tar.gz", b"plain".to_vec())], 1, 1), 1).is_err());
        let mut t = tar_of(&[("a", b'0', b"x")], 5);
        t[124..136].copy_from_slice(b"77777777777\0");
        assert!(tar(&t, 1).is_err());
        assert!(tar(&t[..700], 1).is_err());
    }

    #[test]
    fn source_date_epoch_is_a_number_of_seconds_or_an_error() {
        assert_eq!(source_date_epoch(None), Ok(None));
        assert_eq!(
            source_date_epoch(Some("1700000000")),
            Ok(Some(1_700_000_000))
        );
        assert_eq!(source_date_epoch(Some("0")), Ok(Some(0)));
        for bad in [
            "",
            "now",
            "-1",
            "1.5",
            " 1",
            "99999999999999999999",
            "8589934592",
        ] {
            assert!(source_date_epoch(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn settle_times_reaches_every_file() {
        let dir = std::env::temp_dir().join(format!("pathcraft-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/f"), b"x").unwrap();
        std::fs::write(dir.join("g"), b"y").unwrap();
        settle_times(&dir, 1_700_000_000).unwrap();
        for p in ["a/b/f", "g"] {
            let t = std::fs::metadata(dir.join(p)).unwrap().modified().unwrap();
            let secs = t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
            assert_eq!(secs, 1_700_000_000, "{p}");
        }
        assert!(settle_times(&dir.join("missing"), 1).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
