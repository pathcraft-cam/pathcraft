//! A cutter's half outline in its side view: the points (ρ, h), ρ the distance from the axis
//! and h the height above the tip, from the axis at the tip up to a height, sampled from this
//! crate's own shape functions, so every consumer (the tool drawing, simulation playback) draws
//! the shape the tool cuts with.
//!
//! Source: the shapes are this crate's ([`Cutter::profile`], [`Cutter::section_radius`] and
//! [`ThreadForm`]; their `Source:` notes name the formulas). The outline is the lower envelope,
//! [`Cutter::profile`] at radii from the axis to the rim (the break points exactly: a
//! bull-nose's flat end, a cone's tip flat, a thread mill's core), then the side,
//! [`Cutter::section_radius`], up to the top. A thread mill's runs over its teeth and neck to
//! the top of the neck.

use crate::Cutter;
use crate::ThreadForm;
use pathcraft_geom::m;

/// The steps a rounding (a ball, a bull-nose corner) is sampled in, even in angle, and a thread
/// mill's lower side, closing up towards the rim.
pub const ARC_STEPS: u32 = 256;

/// How often the first step of a rounding is halved towards its start. There the rounding
/// leaves the flat end (or the axis) level, and a chord from its start would lie inside the
/// tool by a share of the step's angle; halved this often the share is far below a line's
/// width.
pub const ARC_HALVINGS: u32 = 10;

/// The steps one tooth of a thread mill is sampled in, between its exact break points.
pub const TOOTH_STEPS: u32 = 64;

/// The most teeth of a thread mill sampled one by one; a tool with more is outlined as a block
/// of the crest diameter ([`Outline::teeth_as_block`]).
pub const MAX_TEETH: u32 = 64;

/// The most points an [`outline`] holds: the radii of the envelope (both ends, a rounding with
/// its halvings, a tip flat, a thread mill's neck and lower side) and a thread mill's side (its
/// tooth steps and break points, three more points).
pub const MAX_POINTS: usize = (4 + 2 * (ARC_STEPS + 1) + ARC_HALVINGS) as usize
    + (MAX_TEETH * TOOTH_STEPS + 1 + 5 * MAX_TEETH) as usize
    + 3;

/// A cutter's half outline ([`outline`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    /// The right half from the axis at the tip to the top: ρ and h never fall along it but
    /// where a thread mill's teeth do. Every number is finite; at most [`MAX_POINTS`].
    pub points: Vec<[f64; 2]>,
    /// The top is below the height where the cutter reaches its diameter: the outline ends
    /// there, narrower.
    pub cut_short: bool,
    /// A thread mill with more than [`MAX_TEETH`] teeth: its teeth are one block of the crest
    /// diameter.
    pub teeth_as_block: bool,
}

/// The half outline of `cutter`, of rim radius `big_r`, up to `top` (a thread mill's to the
/// top of its neck); `None` when its values give no shape. It never panics, whatever the
/// values.
pub fn outline(cutter: &Cutter, big_r: f64, top: f64) -> Option<Outline> {
    let mut points: Vec<[f64; 2]> = Vec::new();
    let mut cut_short = false;
    let mut teeth_as_block = false;
    for rho in envelope_radii(cutter, big_r) {
        let Some(h) = cutter.profile(rho) else {
            continue;
        };
        if h > top {
            cut_short = true;
            break;
        }
        points.push([rho, h]);
    }
    let &[rim, rim_h] = points.last()?;
    if let Some(form) = cutter.thread_form() {
        cut_short = false;
        let neck = form.neck_radius();
        if form.teeth() > MAX_TEETH {
            // The teeth as a block from the first crest's lower edge to the last one's upper.
            points.push([rim, form.teeth_height() - rim_h]);
            teeth_as_block = true;
        } else {
            for h in tooth_heights(&form, rim_h) {
                if let Some(r) = form.section_radius(h) {
                    points.push([r, h]);
                }
            }
        }
        points.push([neck, form.teeth_height()]);
        points.push([neck, form.neck_top()]);
    } else if cut_short {
        // The flutes end before the cutter is as wide as its diameter.
        if let Some(r) = cutter.section_radius(top).filter(|r| r.is_finite()) {
            points.push([r, top]);
        }
    } else if rim_h < top {
        points.push([rim, top]);
    }
    points.dedup();
    points.retain(|p| p.iter().all(|x| x.is_finite()));
    points.truncate(MAX_POINTS);
    Some(Outline {
        points,
        cut_short,
        teeth_as_block,
    })
}

/// The radii the lower envelope is sampled at, rising from the axis to the rim `big_r`: the
/// kind's break points exactly, and a rounding in steps that close up towards the rim, where
/// it turns upright.
fn envelope_radii(cutter: &Cutter, big_r: f64) -> Vec<f64> {
    let mut radii = vec![0.0, big_r];
    if let Some(corner) = cutter.corner_radius()
        && corner > 0.0
        && corner <= big_r
    {
        // Even in angle from where the rounding leaves the flat end to the rim, and the first
        // step halved again and again towards its start.
        let step = std::f64::consts::FRAC_PI_2 / f64::from(ARC_STEPS);
        let at = |angle: f64| big_r - corner + corner * m::sin(angle);
        radii.extend((0..=ARC_STEPS).map(|j| at(step * f64::from(j))));
        let mut angle = step;
        for _ in 0..ARC_HALVINGS {
            angle /= 2.0;
            radii.push(at(angle));
        }
    }
    if let Some(tip) = cutter.tip_diameter() {
        radii.push(tip / 2.0);
    }
    if let Some(form) = cutter.thread_form() {
        // Straight but for a rounded crest, which turns upright at the rim: u in 0..=1 to
        // 1 − (1 − u)², dense towards the rim.
        let eased = |j: u32| {
            let rest = 1.0 - f64::from(j) / f64::from(ARC_STEPS);
            1.0 - rest * rest
        };
        radii.push(form.neck_radius());
        radii.extend((0..=ARC_STEPS).map(|j| big_r * eased(j)));
    }
    radii.retain(|r| r.is_finite() && (0.0..=big_r).contains(r));
    radii.sort_by(f64::total_cmp);
    radii.dedup();
    radii
}

/// The heights a thread mill's side is sampled at above `from` (the first crest's lower edge):
/// every tooth's crest edges and where its flanks meet the core or the next tooth's exactly,
/// and [`TOOTH_STEPS`] steps a tooth between them.
fn tooth_heights(form: &ThreadForm, from: f64) -> Vec<f64> {
    let teeth = form.teeth().min(MAX_TEETH);
    let top = form.teeth_height();
    let c0 = form.crest_height(0);
    let crest = c0 - from;
    // A flank ends at the core, c0 from the tooth's centre, or at the next tooth's, half a
    // pitch from it, whichever is nearer.
    let reach = if form.pitch() > 0.0 {
        c0.min(form.pitch() / 2.0)
    } else {
        c0
    };
    let steps = teeth.saturating_mul(TOOTH_STEPS);
    let mut heights: Vec<f64> = (0..=steps)
        .map(|i| from + (top - from) * f64::from(i) / f64::from(steps.max(1)))
        .collect();
    for k in 0..teeth {
        let c = form.crest_height(k);
        heights.extend([c - reach, c - crest, c, c + crest, c + reach]);
    }
    heights.retain(|h| h.is_finite() && *h > from && *h <= top);
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    heights
}
