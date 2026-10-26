//! Number formatting for G-code words (architecture §6, gcode.md §1).

/// `x` rounded to `decimals` places by `core::fmt` (exact and platform independent), trailing
/// zeros and a trailing point trimmed, negative zero written as `0`. Always a leading digit, never
/// an exponent. `None` for NaN or infinity, which must never reach a G-code line.
pub fn fmt_fixed(x: f64, decimals: usize) -> Option<String> {
    if !x.is_finite() {
        return None;
    }
    let mut s = format!("{x:.decimals$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.').len();
        s.truncate(trimmed);
    }
    if s == "-0" {
        s = "0".to_owned();
    }
    Some(s)
}

/// The value `fmt_fixed` writes, read back.
pub fn rounded(x: f64, decimals: usize) -> Option<f64> {
    fmt_fixed(x, decimals)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(fmt_fixed(1200.0, 1).as_deref(), Some("1200"));
        assert_eq!(fmt_fixed(333.333, 1).as_deref(), Some("333.3"));
        assert_eq!(fmt_fixed(0.5, 3).as_deref(), Some("0.5"));
        assert_eq!(fmt_fixed(-0.0001, 3).as_deref(), Some("0"));
        assert_eq!(fmt_fixed(-0.0, 3).as_deref(), Some("0"));
        assert_eq!(fmt_fixed(-1.25, 3).as_deref(), Some("-1.25"));
        assert_eq!(
            fmt_fixed(1e21, 3).as_deref(),
            Some("1000000000000000000000")
        );
        assert_eq!(fmt_fixed(1e-9, 3).as_deref(), Some("0"));
        // The double nearest 2.0005 is slightly above it, and core::fmt rounds the exact value.
        assert_eq!(fmt_fixed(2.0005, 3).as_deref(), Some("2.001"));
        assert_eq!(fmt_fixed(0.125, 2).as_deref(), Some("0.12")); // exact tie: to even
        assert_eq!(fmt_fixed(18000.0, 0).as_deref(), Some("18000"));
        assert_eq!(fmt_fixed(f64::NAN, 3), None);
        assert_eq!(fmt_fixed(f64::INFINITY, 3), None);
        assert_eq!(rounded(333.36, 1), Some(333.4));
    }
}
