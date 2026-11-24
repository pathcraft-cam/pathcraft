//! The PathCraft icon, drawn in code (AGENTS.md rule 8: no vendor or library artwork; without it
//! eframe would show egui's logo): a dark tile with a stepover path in the theme's accent and
//! a cutter at its end.
//!
//! The shapes are laid out on a square of 64 units and sampled at several points per pixel, so
//! the icon renders at any size with smooth edges: the window icon at [`SIZE`], and the
//! installers' icons at every size they need (`cargo xtask package` includes this file, which
//! therefore uses nothing outside `core` and `alloc`). Only `+`, `-`, `*` and `/` on `f64`, no
//! transcendental function: the same pixels on every platform (architecture §10).

/// The window icon's edge length in pixels.
pub const SIZE: u32 = 64;

/// The largest edge length [`rgba`] renders.
pub const MAX_SIZE: u32 = 1024;

/// The edge of the design square, in units.
const UNITS: f64 = 64.0;

const CLEAR: [u8; 4] = [0, 0, 0, 0];
const TILE: [u8; 4] = [32, 36, 42, 255];
const PATH: [u8; 4] = [90, 170, 230, 255];
const CUTTER: [u8; 4] = [235, 160, 60, 255];

/// Whether (u, v) lies within radius `r` of (cu, cv).
fn inside_circle(u: f64, v: f64, cu: f64, cv: f64, r: f64) -> bool {
    let (du, dv) = (u - cu, v - cv);
    du * du + dv * dv <= r * r
}

/// The colour at the point (u, v) of the design square, in units from its top-left corner.
fn colour_at(u: f64, v: f64) -> [u8; 4] {
    // A rounded tile: corners of radius 12.5.
    let r = 12.5;
    let cu = u.clamp(r, UNITS - r);
    let cv = v.clamp(r, UNITS - r);
    if !inside_circle(u, v, cu, cv, r) {
        return CLEAR;
    }
    // A zigzag stepover path: passes 5 units wide at 18, 30 and 42 joined at alternate ends,
    // and the cutter at the end of the last pass.
    if inside_circle(u, v, 48.5, 42.5, 7.5) {
        return CUTTER;
    }
    let pass = [18.0, 30.0, 42.0]
        .iter()
        .any(|&p: &f64| (v - (p + 0.5)).abs() <= 2.5)
        && (14.0..=51.0).contains(&u);
    let link = ((14.0..=19.0).contains(&u) && (30.0..=43.0).contains(&v))
        || ((46.0..=51.0).contains(&u) && (18.0..=31.0).contains(&v));
    if pass || link { PATH } else { TILE }
}

/// The RGBA pixels (straight alpha, rows from the top) of the icon `size` pixels square, or
/// `None` for a size of 0 or above [`MAX_SIZE`].
pub fn rgba(size: u32) -> Option<Vec<u8>> {
    if size == 0 || size > MAX_SIZE {
        return None;
    }
    // At least 4 × 4 samples per pixel, and at most a quarter unit apart at small sizes.
    let samples = (256 / size).clamp(4, 64);
    let step = UNITS / f64::from(size * samples);
    let count = u64::from(samples * samples);
    let mut px = Vec::with_capacity((size as usize) * (size as usize) * 4);
    for y in 0..size {
        for x in 0..size {
            // Colour sums weighted by alpha, and the alpha sum.
            let mut sum = [0u64; 4];
            for sy in 0..samples {
                for sx in 0..samples {
                    let u = (f64::from(x * samples + sx) + 0.5) * step;
                    let v = (f64::from(y * samples + sy) + 0.5) * step;
                    let c = colour_at(u, v);
                    let a = u64::from(c[3]);
                    for (s, ch) in sum.iter_mut().zip(c.iter().take(3)) {
                        *s += u64::from(*ch) * a;
                    }
                    sum[3] += a;
                }
            }
            let alpha = (sum[3] + count / 2) / count;
            for s in sum.iter().take(3) {
                let ch = (*s + sum[3] / 2).checked_div(sum[3]).unwrap_or(0);
                px.push(u8::try_from(ch).unwrap_or(u8::MAX));
            }
            px.push(u8::try_from(alpha).unwrap_or(u8::MAX));
        }
    }
    Some(px)
}

/// The window icon's RGBA pixels, [`SIZE`] pixels square.
pub fn pixels() -> Vec<u8> {
    rgba(SIZE).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_a_full_rgba_square_with_transparent_corners() {
        let p = pixels();
        assert_eq!(p.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(p[3], 0, "top-left corner is transparent");
        let mid = ((32 * SIZE + 32) * 4) as usize;
        assert_eq!(p[mid + 3], 255);
    }

    #[test]
    fn every_size_keeps_the_shapes_and_sizes_out_of_range_are_refused() {
        assert_eq!(rgba(0), None);
        assert_eq!(rgba(MAX_SIZE + 1), None);
        for size in [16u32, 24, 32, 48, 128, 256, 512] {
            let p = rgba(size).unwrap();
            assert_eq!(p.len(), (size * size * 4) as usize, "{size}");
            let at = |u: f64, v: f64| {
                let x = (u / UNITS * f64::from(size)) as u32;
                let y = (v / UNITS * f64::from(size)) as u32;
                let i = ((y * size + x) * 4) as usize;
                [p[i], p[i + 1], p[i + 2], p[i + 3]]
            };
            // The corner pixel is all but transparent (at 16 px it reaches into the tile).
            assert!(at(0.5, 0.5)[3] < 8, "{size}: corner");
            assert_eq!(at(32.0, 30.5), PATH, "{size}: middle pass");
            assert_eq!(at(48.5, 42.5), CUTTER, "{size}: cutter");
            assert_eq!(at(32.0, 24.5), TILE, "{size}: between passes");
        }
        assert_eq!(rgba(512), rgba(512), "deterministic");
    }
}
