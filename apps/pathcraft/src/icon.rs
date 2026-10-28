//! The window icon, drawn in code (AGENTS.md rule 8: no vendor or library artwork; without it
//! eframe would show egui's logo): a dark tile with a stepover path in the theme's accent and
//! a cutter at its end.

use eframe::egui::IconData;

/// Icon edge length in pixels.
pub const SIZE: u32 = 64;

/// Whether (dx, dy) lies within radius r (integer math).
fn inside_circle(dx: i64, dy: i64, r: i64) -> bool {
    dx * dx + dy * dy <= r * r
}

/// The RGBA pixels of the icon.
pub fn pixels() -> Vec<u8> {
    let n = SIZE as i64;
    let mut px = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            // Rounded tile: corners of radius 12 are transparent.
            let r = 12;
            let cx = x.clamp(r, n - 1 - r);
            let cy = y.clamp(r, n - 1 - r);
            let in_tile = inside_circle(x - cx, y - cy, r);
            // A zigzag stepover path: horizontal passes at rows 18, 30, 42 joined at the ends.
            let pass = [18, 30, 42].iter().any(|&py| (y - py).abs() <= 2) && (14..=50).contains(&x);
            let link = ((14..=18).contains(&x) && (30..=42).contains(&y))
                || ((46..=50).contains(&x) && (18..=30).contains(&y));
            let cutter = inside_circle(x - 48, y - 42, 7);
            let rgba: [u8; 4] = if !in_tile {
                [0, 0, 0, 0]
            } else if cutter {
                [235, 160, 60, 255]
            } else if pass || link {
                [90, 170, 230, 255]
            } else {
                [32, 36, 42, 255]
            };
            px.extend_from_slice(&rgba);
        }
    }
    px
}

pub fn icon() -> IconData {
    IconData {
        rgba: pixels(),
        width: SIZE,
        height: SIZE,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_is_a_full_rgba_square_with_transparent_corners() {
        let p = super::pixels();
        assert_eq!(p.len(), (super::SIZE * super::SIZE * 4) as usize);
        assert_eq!(p[3], 0, "top-left corner is transparent");
        let mid = ((32 * super::SIZE + 32) * 4) as usize;
        assert_eq!(p[mid + 3], 255);
    }
}
