//! The Z-dexel column of the thread region (docs/oracle.md §2c item 2): the material of one
//! vertical column as sorted, disjoint intervals along Z. The material intervals of a thread's
//! wall along such a column are exact (oracle.md §2c items 4 and 5).
//!
//! * **A column** starts as the stock box's interval. A cut removes an interval. A cap removes
//!   everything above a height: a convex tool's cut, whose swept volume meets the column in one
//!   interval reaching up to the tool's top, which stock above would only touch as shank
//!   contact. [`Column::meets`] says whether an interval overlaps material by more than a noise.
//! * **A thread's material in a column.** Take a column at distance `r` from the axis, in the
//!   direction `θ`. On it the phase is `s = z − phase_z ∓ P·θ/2π`, a shift of `z`, so the wall
//!   condition `W(s) ≤ r` (internal) or `W(s) ≥ r` (external) holds on intervals of `s`. They
//!   repeat with period `P`, and their ends lie where the profile's flanks cross `r`, in closed
//!   form. Inside the thread's Z range and ring this is the part's material exactly.
//!
//! Source: interval arithmetic on sets of intervals (R. E. Moore, "Interval Analysis", 1966,
//! ch. 2); the dexel (depth-element) stock model of T. Van Hook, "Real-time shaded NC milling
//! display", SIGGRAPH 1986; the ISO 68-1 basic profile (oracle::thread).

use crate::thread::ThreadKind;
use crate::thread::ThreadSpec;

/// The material of one column: sorted, disjoint, non-empty intervals `[lo, hi]` along Z.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Column {
    pub iv: Vec<(f64, f64)>,
}

impl Column {
    /// A column full from `lo` to `hi`.
    pub fn full(lo: f64, hi: f64) -> Column {
        Column {
            iv: if hi > lo { vec![(lo, hi)] } else { Vec::new() },
        }
    }

    /// Removes `[a, b]`.
    pub fn cut(&mut self, a: f64, b: f64) {
        if b.is_nan() || a.is_nan() || b <= a {
            return;
        }
        let mut out = Vec::with_capacity(self.iv.len() + 1);
        for &(lo, hi) in &self.iv {
            if hi <= a || lo >= b {
                out.push((lo, hi));
                continue;
            }
            if lo < a {
                out.push((lo, a));
            }
            if hi > b {
                out.push((b, hi));
            }
        }
        self.iv = out;
    }

    /// Removes everything above `z`.
    pub fn cap(&mut self, z: f64) {
        self.cut(z, f64::INFINITY);
    }

    /// How far `[a, b]` overlaps the material: the length of the longest overlap (0 if none).
    pub fn overlap(&self, a: f64, b: f64) -> f64 {
        self.iv
            .iter()
            .map(|&(lo, hi)| (hi.min(b) - lo.max(a)).max(0.0))
            .fold(0.0, f64::max)
    }

    /// Whether `[a, b]` overlaps the material by more than `noise`.
    pub fn meets(&self, a: f64, b: f64, noise: f64) -> bool {
        self.overlap(a, b) > noise
    }

    pub fn len(&self) -> usize {
        self.iv.len()
    }

    pub fn is_empty(&self) -> bool {
        self.iv.is_empty()
    }
}

/// The intervals of `[z0, z1]` where the thread's wall makes the column at `(x, y)` part
/// material, exactly. The column must lie in the thread's ring (the caller restricts `[z0, z1]`
/// to the thread's Z range). A stretch that crosses more than `max` turns is an error (the
/// region's `unsupported`), never a shortened answer. For a column outside the ring the wall
/// decides nothing and the result is empty.
pub fn thread_material(
    spec: &ThreadSpec,
    x: f64,
    y: f64,
    z0: f64,
    z1: f64,
    max: usize,
) -> Result<Vec<(f64, f64)>, String> {
    let (r, th, _) = spec.cylindrical([x, y, 0.0]);
    let (ring_lo, ring_hi) = spec.ring_radii();
    if z1.is_nan() || z0.is_nan() || z1 <= z0 || r < ring_lo || r > ring_hi {
        return Ok(Vec::new());
    }
    // Past the crest's cut-off (D116), between it and the basic crest, there is no material:
    // outside an external thread's crest radius, inside an internal one's.
    let (lo, hi) = spec.wall_radii();
    let past_crest = match spec.kind {
        ThreadKind::Internal => r < lo,
        ThreadKind::External => r > hi,
    };
    if past_crest {
        return Ok(Vec::new());
    }
    let p = spec.pitch;
    // Within one period centred on a minor flat (s′ in [−P/2, P/2)), the set where W(s′) ≤ r is
    // |s′| ≤ a, with a = P/8 + (r − r₁)·(5P/16)/(r₂ − r₁): the flanks are linear in |s′|, and
    // run on past the basic flats to the root (D116 (c)). An internal thread's material is
    // W ≤ r: at the root's radius the root flat qualifies too, so the whole period. An external
    // thread's material is W ≥ r, the complement of W < r: at the root's radius nothing has
    // W < r, so no gap at all.
    let a = match spec.kind {
        ThreadKind::Internal if r >= hi => 0.5 * p,
        ThreadKind::External if r <= lo => 0.0,
        _ => spec.flank_line(r).clamp(0.0, 0.5 * p),
    };
    // s = z + offset.
    let offset = spec.phase(th, 0.0);
    let (s0, s1) = (z0 + offset, z1 + offset);
    let mut inside_w: Vec<(f64, f64)> = Vec::new();
    let k0 = ((s0 - a) / p).floor() as i64 - 1;
    let k1 = ((s1 + a) / p).ceil() as i64 + 1;
    // Four more than the turns inside: one period of slack at each end, each widened by one.
    if usize::try_from(k1.saturating_sub(k0)).map_or(true, |n| n > max.saturating_add(4)) {
        return Err(format!(
            "a thread-region column crosses more than {max} turns of the thread"
        ));
    }
    let mut k = k0;
    while k <= k1 {
        let c = k as f64 * p;
        let (lo, hi) = ((c - a).max(s0), (c + a).min(s1));
        if hi > lo && a > 0.0 {
            inside_w.push((lo - offset, hi - offset));
        }
        k += 1;
    }
    match spec.kind {
        // Internal: material where W ≤ r.
        ThreadKind::Internal => Ok(inside_w),
        // External: material where W ≥ r, the complement within [z0, z1].
        ThreadKind::External => {
            let mut out = Vec::new();
            let mut at = z0;
            for (lo, hi) in inside_w {
                if lo > at {
                    out.push((at, lo));
                }
                at = at.max(hi);
            }
            if z1 > at {
                out.push((at, z1));
            }
            Ok(out)
        }
    }
}
