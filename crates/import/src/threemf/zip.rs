//! A minimal, bounded ZIP reader: the central directory, then stored and Deflate entries by name.
//!
//! Source: PKWARE, ".ZIP File Format Specification" (APPNOTE.TXT, version 6.3.10, 2022):
//! §4.3.7 local file header, §4.3.12 central directory file header, §4.3.14 Zip64 end of central
//! directory record, §4.3.15 Zip64 end of central directory locator, §4.3.16 end of central
//! directory record, §4.4.4 general purpose bit flags (bit 0 encrypted, bit 3 data descriptor,
//! bit 6 strong encryption), §4.4.5 compression methods (0 stored, 8 deflated), §4.4.7 CRC-32
//! (the reflected polynomial 0xEDB88320, as in ISO 3309), §4.5.3 Zip64 extended information
//! extra field. Deflate data (RFC 1951) is inflated by `miniz_oxide`.
//!
//! Every offset and size comes from the file, so all of them are checked before use (AGENTS.md
//! rule 3): sizes and counts are capped before anything is allocated, an entry is inflated into
//! at most the size the directory declares (which is capped, absolutely and as a ratio to the
//! compressed size, against zip bombs), and its CRC-32 must match.

use std::fmt;

const EOCD_SIG: u32 = 0x0605_4b50;
const EOCD_LEN: usize = 22;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const ZIP64_LOCATOR_LEN: usize = 20;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_EOCD_LEN: usize = 56;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const CENTRAL_LEN: usize = 46;
const LOCAL_SIG: u32 = 0x0403_4b50;
const LOCAL_LEN: usize = 30;
/// The longest archive comment (a 16-bit length) after the end record.
const MAX_COMMENT: usize = 0xFFFF;

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// Uncompressed entries smaller than this are not held to the compression-ratio cap: tiny
/// entries of repeated text compress far beyond any real model and are harmless.
const RATIO_FLOOR: u64 = 1 << 20;

/// Caps on what an archive may make the reader do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ZipLimits {
    pub max_entries: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_ratio: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    /// No end-of-central-directory record: not a ZIP file, or cut off at the end.
    NotZip,
    /// A structure runs past the end of the file or into the wrong place.
    Truncated {
        what: &'static str,
    },
    /// A record does not start with its signature where the directory says it is.
    BadSignature {
        what: &'static str,
        offset: u64,
    },
    /// The archive spans several disks.
    MultiDisk,
    TooManyEntries {
        limit: usize,
    },
    /// Two entries with the same name (ignoring ASCII case, as OPC part names compare).
    DuplicateName {
        name: String,
    },
    Encrypted {
        name: String,
    },
    UnsupportedMethod {
        name: String,
        method: u16,
    },
    /// The uncompressed size is over the cap for one entry.
    EntryTooLarge {
        name: String,
        size: u64,
        limit: u64,
    },
    /// The entries read so far would uncompress to more than the cap.
    TotalTooLarge {
        limit: u64,
    },
    /// The entry would uncompress to more than `limit` times its compressed size.
    Ratio {
        name: String,
        limit: u64,
    },
    /// The data does not have the size the directory declares.
    SizeMismatch {
        name: String,
    },
    /// The Deflate data is corrupt.
    Inflate {
        name: String,
    },
    Crc {
        name: String,
    },
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotZip => write!(
                f,
                "not a ZIP archive (no end-of-central-directory record; the file may be cut off)"
            ),
            ZipError::Truncated { what } => {
                write!(f, "the ZIP archive is cut off or damaged: {what}")
            }
            ZipError::BadSignature { what, offset } => {
                write!(f, "the ZIP archive is damaged: no {what} at byte {offset}")
            }
            ZipError::MultiDisk => write!(f, "the ZIP archive spans several disks"),
            ZipError::TooManyEntries { limit } => {
                write!(f, "the ZIP archive has more than {limit} entries")
            }
            ZipError::DuplicateName { name } => {
                write!(f, "the ZIP archive holds `{name}` more than once")
            }
            ZipError::Encrypted { name } => write!(f, "`{name}` is encrypted"),
            ZipError::UnsupportedMethod { name, method } => write!(
                f,
                "`{name}` uses ZIP compression method {method}; 3MF allows only stored (0) and Deflate (8)"
            ),
            ZipError::EntryTooLarge { name, size, limit } => write!(
                f,
                "`{name}` uncompresses to {size} bytes; the import limit is {limit}"
            ),
            ZipError::TotalTooLarge { limit } => write!(
                f,
                "the entries read uncompress to more than {limit} bytes, the import limit"
            ),
            ZipError::Ratio { name, limit } => write!(
                f,
                "`{name}` would uncompress to more than {limit} times its compressed size (a zip bomb?)"
            ),
            ZipError::SizeMismatch { name } => write!(
                f,
                "`{name}` does not have the size the ZIP directory declares"
            ),
            ZipError::Inflate { name } => write!(f, "the compressed data of `{name}` is corrupt"),
            ZipError::Crc { name } => write!(f, "`{name}` fails its CRC-32 check (damaged)"),
        }
    }
}

impl std::error::Error for ZipError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    flags: u16,
    method: u16,
    crc: u32,
    compressed: u64,
    uncompressed: u64,
    local_offset: u64,
}

/// An archive whose central directory has been read and checked.
#[derive(Debug)]
pub(crate) struct Archive<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry>,
    limits: ZipLimits,
    /// Uncompressed bytes handed out so far.
    used: u64,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(s.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(s.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    let s = b.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(s.try_into().ok()?))
}

fn to_usize(x: u64, what: &'static str) -> Result<usize, ZipError> {
    usize::try_from(x).map_err(|_| ZipError::Truncated { what })
}

/// The directory's location and size, from the (Zip64) end record.
struct Directory {
    entries: u64,
    size: u64,
    offset: u64,
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8], limits: ZipLimits) -> Result<Self, ZipError> {
        let eocd = find_eocd(bytes).ok_or(ZipError::NotZip)?;
        let dir = read_directory(bytes, eocd)?;
        if dir.entries > limits.max_entries as u64 {
            return Err(ZipError::TooManyEntries {
                limit: limits.max_entries,
            });
        }
        let start = to_usize(dir.offset, "the central directory offset")?;
        let end = start
            .checked_add(to_usize(dir.size, "the central directory size")?)
            .ok_or(ZipError::Truncated {
                what: "the central directory size",
            })?;
        let cd = bytes.get(start..end).ok_or(ZipError::Truncated {
            what: "the central directory lies outside the file",
        })?;
        // Bounded by max_entries above.
        let mut entries: Vec<Entry> = Vec::with_capacity(dir.entries as usize);
        let mut seen = std::collections::BTreeSet::new();
        let mut at = 0usize;
        for _ in 0..dir.entries {
            let (entry, next) = read_central(cd, at, start)?;
            if !seen.insert(entry.name.to_ascii_lowercase()) {
                return Err(ZipError::DuplicateName { name: entry.name });
            }
            entries.push(entry);
            at = next;
        }
        Ok(Archive {
            bytes,
            entries,
            limits,
            used: 0,
        })
    }

    /// The entry with this name, ignoring ASCII case (OPC part names compare that way).
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// Every entry, in directory order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The uncompressed bytes of an entry, checked against its size and CRC-32.
    pub fn read(&mut self, e: &Entry) -> Result<Vec<u8>, ZipError> {
        let name = || e.name.clone();
        if e.flags & 0x0041 != 0 {
            return Err(ZipError::Encrypted { name: name() });
        }
        if e.method != STORED && e.method != DEFLATED {
            return Err(ZipError::UnsupportedMethod {
                name: name(),
                method: e.method,
            });
        }
        if e.uncompressed > self.limits.max_entry_bytes {
            return Err(ZipError::EntryTooLarge {
                name: name(),
                size: e.uncompressed,
                limit: self.limits.max_entry_bytes,
            });
        }
        let used = self.used.saturating_add(e.uncompressed);
        if used > self.limits.max_total_bytes {
            return Err(ZipError::TotalTooLarge {
                limit: self.limits.max_total_bytes,
            });
        }
        if e.uncompressed > RATIO_FLOOR
            && e.uncompressed > e.compressed.saturating_mul(self.limits.max_ratio)
        {
            return Err(ZipError::Ratio {
                name: name(),
                limit: self.limits.max_ratio,
            });
        }
        let local = to_usize(e.local_offset, "a local header offset")?;
        if u32_at(self.bytes, local) != Some(LOCAL_SIG) {
            return Err(ZipError::BadSignature {
                what: "local file header",
                offset: e.local_offset,
            });
        }
        let trunc = ZipError::Truncated {
            what: "an entry's data runs past the end of the file",
        };
        let name_len = u16_at(self.bytes, local + 26).ok_or(trunc.clone())?;
        let extra_len = u16_at(self.bytes, local + 28).ok_or(trunc.clone())?;
        let data_start = local
            .checked_add(LOCAL_LEN + usize::from(name_len) + usize::from(extra_len))
            .ok_or(trunc.clone())?;
        let data_end = data_start
            .checked_add(to_usize(e.compressed, "an entry's compressed size")?)
            .ok_or(trunc.clone())?;
        let data = self.bytes.get(data_start..data_end).ok_or(trunc)?;
        let size = to_usize(e.uncompressed, "an entry's size")?;
        let out = if e.method == STORED {
            if e.compressed != e.uncompressed {
                return Err(ZipError::SizeMismatch { name: name() });
            }
            data.to_vec()
        } else {
            match miniz_oxide::inflate::decompress_to_vec_with_limit(data, size) {
                Ok(v) => v,
                Err(err) if err.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => {
                    return Err(ZipError::SizeMismatch { name: name() });
                }
                Err(_) => return Err(ZipError::Inflate { name: name() }),
            }
        };
        if out.len() != size {
            return Err(ZipError::SizeMismatch { name: name() });
        }
        if crc32(&out) != e.crc {
            return Err(ZipError::Crc { name: name() });
        }
        self.used = used;
        Ok(out)
    }
}

/// The offset of the end-of-central-directory record: the last one whose comment ends exactly
/// at the end of the file.
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(EOCD_LEN)?;
    let first = last.saturating_sub(MAX_COMMENT);
    (first..=last).rev().find(|&at| {
        u32_at(bytes, at) == Some(EOCD_SIG)
            && u16_at(bytes, at + 20).is_some_and(|c| at + EOCD_LEN + usize::from(c) == bytes.len())
    })
}

fn read_directory(bytes: &[u8], eocd: usize) -> Result<Directory, ZipError> {
    let field16 = |k: usize| u16_at(bytes, eocd + k).unwrap_or(0);
    let field32 = |k: usize| u32_at(bytes, eocd + k).unwrap_or(0);
    let (disk, cd_disk) = (field16(4), field16(6));
    let (on_disk, total) = (field16(8), field16(10));
    let (size, offset) = (field32(12), field32(16));
    let locator = eocd
        .checked_sub(ZIP64_LOCATOR_LEN)
        .filter(|&at| u32_at(bytes, at) == Some(ZIP64_LOCATOR_SIG));
    let Some(loc) = locator else {
        if disk != 0 || cd_disk != 0 || on_disk != total {
            return Err(ZipError::MultiDisk);
        }
        return Ok(Directory {
            entries: u64::from(total),
            size: u64::from(size),
            offset: u64::from(offset),
        });
    };
    // Zip64: the locator points at the Zip64 end record, which holds the 64-bit values.
    let trunc = ZipError::Truncated {
        what: "the Zip64 end-of-central-directory record",
    };
    let loc_disk = u32_at(bytes, loc + 4).ok_or(trunc.clone())?;
    let at64 = u64_at(bytes, loc + 8).ok_or(trunc.clone())?;
    let disks = u32_at(bytes, loc + 16).ok_or(trunc.clone())?;
    if loc_disk != 0 || disks > 1 {
        return Err(ZipError::MultiDisk);
    }
    let r = to_usize(at64, "the Zip64 end-of-central-directory offset")?;
    if r.checked_add(ZIP64_EOCD_LEN).is_none_or(|end| end > loc) {
        return Err(trunc);
    }
    if u32_at(bytes, r) != Some(ZIP64_EOCD_SIG) {
        return Err(ZipError::BadSignature {
            what: "Zip64 end-of-central-directory record",
            offset: at64,
        });
    }
    let disk64 = u32_at(bytes, r + 16).ok_or(trunc.clone())?;
    let cd_disk64 = u32_at(bytes, r + 20).ok_or(trunc.clone())?;
    let on_disk64 = u64_at(bytes, r + 24).ok_or(trunc.clone())?;
    let total64 = u64_at(bytes, r + 32).ok_or(trunc.clone())?;
    if disk64 != 0 || cd_disk64 != 0 || on_disk64 != total64 {
        return Err(ZipError::MultiDisk);
    }
    Ok(Directory {
        entries: total64,
        size: u64_at(bytes, r + 40).ok_or(trunc.clone())?,
        offset: u64_at(bytes, r + 48).ok_or(trunc)?,
    })
}

/// One central directory header at `at` in `cd`; returns it and the offset of the next one.
/// `cd_start` is the directory's offset in the file: every entry's data must lie before it.
fn read_central(cd: &[u8], at: usize, cd_start: usize) -> Result<(Entry, usize), ZipError> {
    let trunc = ZipError::Truncated {
        what: "a central directory header",
    };
    if u32_at(cd, at) != Some(CENTRAL_SIG) {
        return Err(if at.saturating_add(4) > cd.len() {
            trunc
        } else {
            ZipError::BadSignature {
                what: "central directory header",
                offset: (cd_start as u64).saturating_add(at as u64),
            }
        });
    }
    let h = |k: usize| u16_at(cd, at + k).ok_or(trunc.clone());
    let w = |k: usize| u32_at(cd, at + k).ok_or(trunc.clone());
    let flags = h(8)?;
    let method = h(10)?;
    let crc = w(16)?;
    let compressed32 = w(20)?;
    let uncompressed32 = w(24)?;
    let name_len = usize::from(h(28)?);
    let extra_len = usize::from(h(30)?);
    let comment_len = usize::from(h(32)?);
    let disk = h(34)?;
    let offset32 = w(42)?;
    let name_at = at + CENTRAL_LEN;
    let extra_at = name_at + name_len;
    let next = extra_at + extra_len + comment_len;
    let raw_name = cd.get(name_at..extra_at).ok_or(trunc.clone())?;
    let extra = cd
        .get(extra_at..extra_at + extra_len)
        .ok_or(trunc.clone())?;
    if next > cd.len() {
        return Err(trunc);
    }
    let name = String::from_utf8_lossy(raw_name).into_owned();
    let mut uncompressed = u64::from(uncompressed32);
    let mut compressed = u64::from(compressed32);
    let mut local_offset = u64::from(offset32);
    let mut disk = u32::from(disk);
    // The Zip64 extra field holds, in this order, each value whose 32-bit field is all ones.
    let wants64 = uncompressed32 == u32::MAX
        || compressed32 == u32::MAX
        || offset32 == u32::MAX
        || disk == 0xFFFF;
    if wants64 {
        let z = zip64_extra(extra).ok_or(ZipError::Truncated {
            what: "a Zip64 extra field is missing",
        })?;
        let mut k = 0usize;
        let mut next64 = || {
            let v = u64_at(z, k);
            k += 8;
            v.ok_or(ZipError::Truncated {
                what: "a Zip64 extra field is too short",
            })
        };
        if uncompressed32 == u32::MAX {
            uncompressed = next64()?;
        }
        if compressed32 == u32::MAX {
            compressed = next64()?;
        }
        if offset32 == u32::MAX {
            local_offset = next64()?;
        }
        if disk == 0xFFFF {
            disk = u32_at(z, k).ok_or(ZipError::Truncated {
                what: "a Zip64 extra field is too short",
            })?;
        }
    }
    if disk != 0 {
        return Err(ZipError::MultiDisk);
    }
    if local_offset >= cd_start as u64 {
        return Err(ZipError::Truncated {
            what: "an entry's local header offset points past its data",
        });
    }
    Ok((
        Entry {
            name,
            flags,
            method,
            crc,
            compressed,
            uncompressed,
            local_offset,
        },
        next,
    ))
}

/// The data of the Zip64 extended information field (header ID 1) in an extra block.
fn zip64_extra(extra: &[u8]) -> Option<&[u8]> {
    let mut at = 0usize;
    while at.checked_add(4)? <= extra.len() {
        let id = u16_at(extra, at)?;
        let len = usize::from(u16_at(extra, at + 2)?);
        let data = extra.get(at + 4..at + 4 + len)?;
        if id == 0x0001 {
            return Some(data);
        }
        at += 4 + len;
    }
    None
}

#[allow(clippy::indexing_slicing)] // `i` < 256 by the loop bound, in a constant.
const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC-32 of the ZIP format (APPNOTE §4.4.7).
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut c = u32::MAX;
    for &b in data {
        let i = ((c ^ u32::from(b)) & 0xFF) as usize;
        c = CRC_TABLE.get(i).copied().unwrap_or(0) ^ (c >> 8);
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_check_value() {
        // The standard check value of CRC-32 (ISO 3309) over the ASCII digits 1 to 9.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn zip64_extra_is_found_among_others() {
        let mut extra = vec![0x99, 0x99, 2, 0, 7, 7];
        extra.extend_from_slice(&[1, 0, 8, 0]);
        extra.extend_from_slice(&5u64.to_le_bytes());
        assert_eq!(zip64_extra(&extra), Some(&5u64.to_le_bytes()[..]));
        assert_eq!(zip64_extra(&[1, 0, 9, 0, 1]), None);
    }
}
