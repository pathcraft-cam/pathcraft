//! The installers' icons, rendered from the app's icon drawn in code (`apps/pathcraft/src/icon.rs`,
//! AGENTS.md rule 8): a PNG per size for the Linux packages and macOS, and a Windows `.ico` for
//! the NSIS setup. Generated at packaging time, never committed.
//!
//! Source: W3C, "Portable Network Graphics (PNG) Specification (Second Edition)" (ISO/IEC
//! 15948:2003): the signature (5.2), chunk layout and CRC (5.3, 5.5), IHDR with colour type 6
//! (11.2.2), IDAT as a zlib stream of filtered scanlines with filter type 0 (9.2, 10), IEND
//! (11.2.5). Microsoft Learn, "Icons" (Win32 UI): the ICO file's ICONDIR and ICONDIRENTRY
//! records, an image either a PNG or a DIB (BITMAPINFOHEADER with the height doubled, the 32-bit
//! BGRA pixels bottom-up, then the 1-bit AND mask with rows padded to 32 bits); a width or
//! height of 0 in an entry means 256.

use std::io::Write as _;

/// The sizes rendered as PNG (the freedesktop hicolor theme's common sizes up to 512).
pub const PNG_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256, 512];

/// The sizes in the `.ico`: Windows' shell and the setup pick from these.
pub const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Result<(), String> {
    let len = u32::try_from(data.len()).map_err(|_| "png: chunk too large".to_owned())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    Ok(())
}

/// The PNG of `size` × `size` RGBA pixels (8 bits per channel, straight alpha).
pub fn png(size: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let row = (size as usize) * 4;
    if size == 0 || rgba.len() != row * (size as usize) {
        return Err(format!(
            "png: {} bytes are not {size} × {size} RGBA pixels",
            rgba.len()
        ));
    }
    let mut raw = Vec::with_capacity(rgba.len() + size as usize);
    for line in rgba.chunks(row) {
        raw.push(0); // filter type 0: None
        raw.extend_from_slice(line);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&raw).map_err(|e| format!("png: {e}"))?;
    let idat = z.finish().map_err(|e| format!("png: {e}"))?;
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    // Bit depth 8, colour type 6 (RGBA), compression 0, filter 0, no interlace.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr)?;
    chunk(&mut out, b"IDAT", &idat)?;
    chunk(&mut out, b"IEND", &[])?;
    Ok(out)
}

/// The DIB of an ICO image: BITMAPINFOHEADER, BGRA rows bottom-up, the AND mask (all zero: the
/// alpha channel decides).
fn dib(size: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let n = size as usize;
    if rgba.len() != n * n * 4 {
        return Err(format!(
            "ico: {} bytes are not {size} × {size} RGBA",
            rgba.len()
        ));
    }
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + rgba.len() + mask_row * n);
    let height = size
        .checked_mul(2)
        .ok_or_else(|| format!("ico: size {size}"))?;
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    for v in [0u32, 0, 0, 0, 0, 0] {
        // compression (BI_RGB), image size, resolution x and y, colours used and important
        out.extend_from_slice(&v.to_le_bytes());
    }
    for line in rgba.chunks(n * 4).rev() {
        for p in line.chunks(4) {
            if let [r, g, b, a] = p {
                out.extend_from_slice(&[*b, *g, *r, *a]);
            }
        }
    }
    out.resize(out.len() + mask_row * n, 0);
    Ok(out)
}

/// The `.ico` of the icon at each of `sizes` (each 1 to 256): 256 as a PNG, the others as DIBs,
/// which every Windows version reads.
pub fn ico(sizes: &[u32], render: &dyn Fn(u32) -> Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let count = u16::try_from(sizes.len()).map_err(|_| "ico: too many sizes".to_owned())?;
    let mut images = Vec::new();
    for &s in sizes {
        if s == 0 || s > 256 {
            return Err(format!(
                "ico: an icon of {s} px does not fit the format (1 to 256)"
            ));
        }
        let rgba = render(s).ok_or_else(|| format!("ico: no icon at {s} px"))?;
        images.push((
            s,
            if s == 256 {
                png(s, &rgba)?
            } else {
                dib(s, &rgba)?
            },
        ));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (s, data) in &images {
        let side = u8::try_from(*s).unwrap_or(0); // 256 is written as 0
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        let len = u32::try_from(data.len()).map_err(|_| "ico: image too large".to_owned())?;
        let at = u32::try_from(offset).map_err(|_| "ico: file too large".to_owned())?;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    fn be32(b: &[u8], at: usize) -> u32 {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    fn le32(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Decodes a PNG of this writer: (width, height, RGBA), every CRC checked.
    fn unpng(p: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        let mut at = 8;
        let (mut w, mut h, mut idat) = (0, 0, Vec::new());
        let mut kinds = Vec::new();
        while at < p.len() {
            let len = be32(p, at) as usize;
            let kind = &p[at + 4..at + 8];
            let data = &p[at + 8..at + 8 + len];
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(data);
            assert_eq!(crc.sum(), be32(p, at + 8 + len));
            if kind == b"IHDR" {
                w = be32(data, 0);
                h = be32(data, 4);
                assert_eq!(&data[8..], &[8, 6, 0, 0, 0]);
            } else if kind == b"IDAT" {
                idat.extend_from_slice(data);
            }
            kinds.push(String::from_utf8(kind.to_vec()).unwrap());
            at += 12 + len;
        }
        assert_eq!(kinds, ["IHDR", "IDAT", "IEND"]);
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&idat[..])
            .read_to_end(&mut raw)
            .unwrap();
        let row = w as usize * 4;
        let mut px = Vec::new();
        for line in raw.chunks(row + 1) {
            assert_eq!(line[0], 0);
            px.extend_from_slice(&line[1..]);
        }
        assert_eq!(px.len(), row * h as usize);
        (w, h, px)
    }

    #[test]
    fn the_png_reads_back_with_the_drawn_pixels_at_every_size() {
        for &s in PNG_SIZES {
            let rgba = crate::app_icon::rgba(s).unwrap();
            let p = png(s, &rgba).unwrap();
            assert_eq!(unpng(&p), (s, s, rgba), "{s}");
        }
        assert!(png(2, &[0; 15]).is_err());
        assert!(png(0, &[]).is_err());
    }

    #[test]
    fn the_ico_has_an_entry_per_size_256_as_png_the_rest_as_dib() {
        let render = |s: u32| crate::app_icon::rgba(s);
        let ico = ico(ICO_SIZES, &render).unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, ICO_SIZES.len() as u8, 0]);
        for (i, &s) in ICO_SIZES.iter().enumerate() {
            let e = 6 + 16 * i;
            assert_eq!(ico[e], if s == 256 { 0 } else { s as u8 }, "{s}");
            let len = le32(&ico, e + 8) as usize;
            let at = le32(&ico, e + 12) as usize;
            let img = &ico[at..at + len];
            let rgba = render(s).unwrap();
            if s == 256 {
                assert_eq!(unpng(img), (s, s, rgba));
            } else {
                assert_eq!(le32(img, 0), 40);
                assert_eq!(le32(img, 4), s);
                assert_eq!(le32(img, 8), 2 * s);
                // The top-left pixel is the last row's first pixel, in BGRA.
                let n = s as usize;
                let top_left = 40 + (n - 1) * n * 4;
                assert_eq!(
                    &img[top_left..top_left + 4],
                    &[rgba[2], rgba[1], rgba[0], rgba[3]]
                );
                assert_eq!(len, 40 + n * n * 4 + n.div_ceil(32) * 4 * n);
            }
        }
        assert!(
            super::ico(&[512], &render)
                .unwrap_err()
                .contains("1 to 256")
        );
        assert!(super::ico(&[2000], &|_| None).is_err());
    }
}
