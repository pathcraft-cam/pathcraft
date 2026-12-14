//! The tool drawing (M2i.4): a tool's side view worked out from its own values, to scale, with
//! its dimensions. No picture is stored anywhere (golden rule 8): the cutter's outline is
//! sampled from the tool crate's shape functions, so a new cutter kind or a changed formula
//! shows here as it cuts.
//!
//! Source: the shapes are `pathcraft_tool`'s ([`Cutter::profile`], [`Cutter::section_radius`]
//! and the thread mill's `ThreadForm`; their `Source:` notes name the formulas). The dimensions
//! follow the general conventions of technical drawings (ISO 129-1, in our own words): a
//! dimension line parallel to what it measures, between extension lines, ending in ticks, with
//! its value beside it.
//!
//! This file is the geometry, in mm and without egui: [`drawing`] gives the half outline (ρ, the
//! distance from the axis, and h, the height above the tip) of the cutter, the shank and the
//! holder's sections, and the [`Dimension`]s with the form field each belongs to. [`widget`]
//! puts it on the screen.
//!
//! * The cutter's outline is its lower envelope, [`Cutter::profile`] at radii from the axis to
//!   the rim (the break points exactly: a bull-nose's flat end, a cone's tip flat, a thread
//!   mill's core), then its side, [`Cutter::section_radius`], up to the flute length. A thread
//!   mill's runs over its teeth and neck to the top of the neck. The diameter is the effective
//!   one (a measured diameter replaces the nominal one, as everywhere).
//! * The shank runs from there to the stickout, the holder's sections stand as given.
//! * **Hostile values** (golden rule 3): a tool being typed in is not a valid one. A value that
//!   leaves no shape to draw (not finite, not above 0, a cutter that is none) refuses the whole
//!   drawing with a sentence naming the field by its label ([`drawing`]'s `Err`), shown in the
//!   picture's place; the sentence holds no value, which the field shows in the user's units. A part that cannot be drawn while the rest can (a shank shorter than the flutes, a
//!   holder section that is no frustum, more teeth or sections than [`MAX_TEETH`] and
//!   [`MAX_HOLDER`]) is left out or simplified with a note ([`Drawing::notes`]), shown under the
//!   picture. Nothing is drawn differently from the values without saying so.

use pathcraft_geom::m;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

mod link;
pub(crate) use link::drawing_ui;
pub mod widget;

/// A point of the side view in mm: ρ (the distance from the axis) and h (the height above the
/// tip).
pub type Point = [f64; 2];

/// The steps a rounding (a ball, a bull-nose corner) is sampled in, even in angle, and a thread
/// mill's lower side, closing up towards the rim.
const ARC_STEPS: u32 = 256;

/// How often the first step of a rounding is halved towards its start. There the rounding
/// leaves the flat end (or the axis) level, and a chord from its start would lie inside the
/// tool by a share of the step's angle; halved this often the share is far below a line's
/// width.
const ARC_HALVINGS: u32 = 10;

/// The steps one tooth of a thread mill is sampled in, between its exact break points.
const TOOTH_STEPS: u32 = 64;

/// The most teeth of a thread mill drawn one by one; a tool with more shows them as a block of
/// the crest diameter, with a note.
pub const MAX_TEETH: u32 = 64;

/// The most holder sections drawn; the rest are left out, with a note.
pub const MAX_HOLDER: usize = 64;

/// What a dimension of the drawing measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dim {
    /// The cutting diameter (the measured one when set).
    Diameter,
    FluteLength,
    ShankDiameter,
    Stickout,
    /// A cone kind's included angle, a thread mill's form angle.
    Angle,
    /// A bull-nose end mill's corner radius.
    CornerRadius,
    /// A cone kind's tip flat.
    TipDiameter,
    NeckDiameter,
    NeckLength,
    /// The distance between a multi-form thread mill's teeth.
    Pitch,
}

/// Where a dimension lies in the side view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Span {
    /// A diameter: from −`r` to `r` across the axis at height `h`.
    Across { r: f64, h: f64 },
    /// A length along the axis from `h0` up to `h1`, of the outline at radius `rho`.
    Along { h0: f64, h1: f64, rho: f64 },
    /// The angle at `apex` between the rays towards `a` and `b`.
    Angle { apex: Point, a: Point, b: Point },
    /// A radius `r` about `centre`, shown where the rounding is nearest the corner.
    Radius { centre: Point, r: f64 },
}

impl Span {
    /// The points the dimension is drawn between or about.
    pub fn points(&self) -> Vec<Point> {
        match *self {
            Span::Across { r, h } => vec![[-r, h], [r, h]],
            Span::Along { h0, h1, rho } => vec![[rho, h0], [rho, h1]],
            Span::Angle { apex, a, b } => vec![apex, a, b],
            Span::Radius { centre, r } => vec![centre, [centre[0] + r, centre[1]]],
        }
    }
}

/// One dimension: what it measures, its value (mm, or degrees for [`Dim::Angle`]), where it
/// lies, and the field of the tool's editor it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dimension {
    pub dim: Dim,
    pub value: f64,
    pub span: Span,
    /// The field's name as its editor labels it, without the unit: "Flute length".
    pub name: &'static str,
    /// The field's pointer in a tool entry (`/tool/flute_length`, `/tool/cutter/d`): the key
    /// of its field in the tool's form, which is how the two are highlighted together.
    pub field: &'static str,
}

impl Dimension {
    /// Whether the value is an angle in degrees (a length in mm otherwise).
    pub fn is_angle(&self) -> bool {
        self.dim == Dim::Angle
    }
}

/// A holder section as drawn: its radius `r0` at height `h0` and `r1` at `h1` above the tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    pub h0: f64,
    pub h1: f64,
    pub r0: f64,
    pub r1: f64,
}

/// A tool's side view in mm ([`drawing`]). Every number in it is finite.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// The right half of the cutter's outline from the axis at the tip to its top: ρ and h
    /// never fall along it but where a thread mill's teeth do. The left half mirrors it.
    pub cutter: Vec<Point>,
    /// The height the cutter's outline ends at: the flute length, a thread mill's neck top.
    pub cutter_top: f64,
    /// The shank's radius; it runs from [`Drawing::cutter_top`] to [`Drawing::stickout`].
    /// `None` when the stickout leaves it no length (see the notes).
    pub shank: Option<f64>,
    /// The holder face's height above the tip.
    pub stickout: f64,
    pub holder: Vec<Frustum>,
    pub dims: Vec<Dimension>,
    /// What is left out or simplified, each a sentence for the user.
    pub notes: Vec<String>,
    /// The height of everything drawn, above 0.
    pub height: f64,
    /// The largest radius of everything drawn, above 0.
    pub radius: f64,
}

impl Drawing {
    /// The dimension of the form field `field` (a pointer as [`Dimension::field`]).
    pub fn dim_of(&self, field: &str) -> Option<&Dimension> {
        self.dims.iter().find(|d| d.field == field)
    }

    /// The cutter's radius at height `h` as the outline draws it: the largest ρ of the
    /// polyline at `h` (the teeth of a thread mill make it no function of ρ). `None` outside
    /// the outline's heights.
    pub fn outline_radius(&self, h: f64) -> Option<f64> {
        let mut widest: Option<f64> = None;
        for pair in self.cutter.windows(2) {
            let [[r0, h0], [r1, h1]] = *pair else {
                continue;
            };
            let (lo, hi) = if h0 <= h1 { (h0, h1) } else { (h1, h0) };
            if !(lo..=hi).contains(&h) {
                continue;
            }
            let r = if hi > lo {
                r0 + (r1 - r0) * (h - h0) / (h1 - h0)
            } else {
                r0.max(r1)
            };
            widest = Some(widest.map_or(r, |w| w.max(r)));
        }
        widest
    }
}

/// `x`, or that the field named `name` must be above 0. The sentence names no value: the
/// field shows it, in the user's units.
fn positive(name: &str, x: f64) -> Result<f64, String> {
    if x.is_finite() && x > 0.0 {
        Ok(x)
    } else {
        Err(format!("{name} must be a number above 0"))
    }
}

/// The label of the field that `pathcraft_tool`'s check names `field` (`cutter.r`).
fn field_label(field: &str) -> &'static str {
    match field {
        "cutter.d" => "Cutter diameter",
        "cutter.r" => "Corner radius",
        "cutter.angle" => "Included angle",
        "cutter.tip_d" => "Tip diameter",
        "cutter.tip_flat" => "Tip flat",
        "cutter.form_angle" => "Form angle",
        "cutter.crest_flat" => "Crest flat",
        "cutter.crest_r" => "Crest radius",
        "cutter.teeth" => "Teeth",
        "cutter.pitch" => "Pitch",
        "cutter.neck_d" => "Neck diameter",
        "cutter.neck_len" => "Neck length",
        "measured_d" => "Measured diameter",
        "flute_length" => "Flute length",
        "shank_d" => "Shank diameter",
        "stickout" => "Stickout",
        _ => "A value of the cutter",
    }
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
fn tooth_heights(form: &pathcraft_tool::ThreadForm, from: f64) -> Vec<f64> {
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

/// The cutter's half outline up to `top` and the notes it gives rise to.
fn cutter_outline(
    cutter: &Cutter,
    big_r: f64,
    top: f64,
) -> Result<(Vec<Point>, Vec<String>), String> {
    let mut notes = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    let mut cut_short = false;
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
    let Some(&[rim, rim_h]) = points.last() else {
        return Err(format!(
            "the values of the {} give no shape",
            cutter.kind_name()
        ));
    };
    if let Some(form) = cutter.thread_form() {
        let neck = form.neck_radius();
        if form.teeth() > MAX_TEETH {
            // The teeth as a block from the first crest's lower edge to the last one's upper.
            points.push([rim, form.teeth_height() - rim_h]);
            notes.push(format!(
                "{} teeth are too many to draw one by one: they are shown as a block of the \
                 cutter diameter",
                form.teeth()
            ));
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
        notes.push(format!(
            "The flutes end below the height where the {} reaches its diameter",
            cutter.kind_name()
        ));
    } else if rim_h < top {
        points.push([rim, top]);
    }
    points.dedup();
    Ok((points, notes))
}

/// The holder's sections that are frusta standing at or above the stickout, and a note for
/// each one that is not and for those past [`MAX_HOLDER`].
fn holder_sections(tool: &Tool, notes: &mut Vec<String>) -> Vec<Frustum> {
    let mut out = Vec::new();
    for (i, s) in tool.holder.iter().enumerate().take(MAX_HOLDER) {
        let n = i.saturating_add(1);
        let sizes = [s.z0, s.z1, s.d0, s.d1];
        let why = if sizes.iter().any(|x| !x.is_finite()) {
            Some("a value is not a finite number")
        } else if s.d0 <= 0.0 || s.d1 <= 0.0 {
            Some("a diameter is not above 0")
        } else if s.z1 <= s.z0 {
            Some("its top is not above its bottom")
        } else if s.z0 < tool.stickout {
            Some("it starts below the stickout")
        } else {
            None
        };
        match why {
            Some(why) => notes.push(format!("Holder section {n} is not drawn: {why}")),
            None => out.push(Frustum {
                h0: s.z0,
                h1: s.z1,
                r0: s.d0 / 2.0,
                r1: s.d1 / 2.0,
            }),
        }
    }
    if tool.holder.len() > MAX_HOLDER {
        notes.push(format!(
            "Only the first {MAX_HOLDER} of {} holder sections are drawn",
            tool.holder.len()
        ));
    }
    out
}

/// The dimensions of the cutter's own fields: a bull-nose's corner radius, a cone kind's angle
/// and tip, a thread mill's form angle, pitch and neck.
fn cutter_dims(cutter: &Cutter, big_r: f64, dims: &mut Vec<Dimension>) {
    if let Cutter::Bull { r, .. } = *cutter {
        dims.push(Dimension {
            dim: Dim::CornerRadius,
            value: r,
            span: Span::Radius {
                centre: [big_r - r, r],
                r,
            },
            name: "Corner radius",
            field: "/tool/cutter/r",
        });
    }
    if let (Some(angle), Some(tip), Some(height)) = (
        cutter.included_angle(),
        cutter.tip_diameter(),
        cutter.cone_height(),
    ) {
        let a = tip / 2.0;
        // The flanks meet on the axis, below the tip by the height of the cone the tip flat
        // cuts off (similar triangles; the tip is narrower than the body, so R − a is above 0).
        let apex = -a * height / (big_r - a);
        dims.push(Dimension {
            dim: Dim::Angle,
            value: angle,
            span: Span::Angle {
                apex: [0.0, apex],
                a: [-big_r, height],
                b: [big_r, height],
            },
            name: "Included angle",
            field: "/tool/cutter/angle",
        });
        let engraver = matches!(cutter, Cutter::Engraver { .. });
        dims.push(Dimension {
            dim: Dim::TipDiameter,
            value: tip,
            span: Span::Across { r: a, h: 0.0 },
            name: if engraver { "Tip flat" } else { "Tip diameter" },
            field: if engraver {
                "/tool/cutter/tip_flat"
            } else {
                "/tool/cutter/tip_d"
            },
        });
    }
    if let (
        Cutter::ThreadMill {
            form_angle,
            neck_d,
            neck_len,
            ..
        },
        Some(form),
    ) = (*cutter, cutter.thread_form())
    {
        let neck = form.neck_radius();
        let c0 = form.crest_height(0);
        // The lowest tooth's flanks leave the core at the tip and at 2 c₀ and would meet
        // c₀ / tan(α/2) outside it.
        let apex = neck + c0 / form.tan_half_angle();
        if apex.is_finite() {
            dims.push(Dimension {
                dim: Dim::Angle,
                value: form_angle,
                span: Span::Angle {
                    apex: [apex, c0],
                    a: [neck, 0.0],
                    b: [neck, 2.0 * c0],
                },
                name: "Form angle",
                field: "/tool/cutter/form_angle",
            });
        }
        if form.teeth() >= 2 {
            dims.push(Dimension {
                dim: Dim::Pitch,
                value: form.pitch(),
                span: Span::Along {
                    h0: c0,
                    h1: form.crest_height(1),
                    rho: big_r,
                },
                name: "Pitch",
                field: "/tool/cutter/pitch",
            });
        }
        dims.push(Dimension {
            dim: Dim::NeckDiameter,
            value: neck_d,
            span: Span::Across {
                r: neck,
                h: form.teeth_height() + neck_len / 2.0,
            },
            name: "Neck diameter",
            field: "/tool/cutter/neck_d",
        });
        dims.push(Dimension {
            dim: Dim::NeckLength,
            value: neck_len,
            span: Span::Along {
                h0: form.teeth_height(),
                h1: form.neck_top(),
                rho: neck,
            },
            name: "Neck length",
            field: "/tool/cutter/neck_len",
        });
    }
}

/// The side view of `tool`, or why there is none: a sentence that names the value at fault,
/// for the user (module docs). It never panics, whatever the values.
pub fn drawing(tool: &Tool) -> Result<Drawing, String> {
    let measured = tool.measured_d.is_some();
    let (d_name, d_field) = if measured {
        ("Measured diameter", "/tool/measured_d")
    } else {
        ("Cutter diameter", "/tool/cutter/d")
    };
    let big_r = positive(d_name, tool.effective_diameter())? / 2.0;
    let flute = positive("Flute length", tool.flute_length)?;
    let shank_r = positive("Shank diameter", tool.shank_d)? / 2.0;
    let stickout = positive("Stickout", tool.stickout)?;
    let cutter = tool.effective_cutter();
    if cutter.profile(0.0).is_none() {
        // The tool's own check names the field at fault; what is wrong with its value, the
        // field itself says, in the user's units.
        let kind = cutter.kind_name();
        return Err(match tool.validate() {
            Err(e) => format!(
                "{} gives the {kind} no shape (see the field)",
                field_label(&e.field)
            ),
            Ok(()) => format!("the values of the {kind} give no shape"),
        });
    }
    let form = cutter.thread_form();
    let cutter_top = form.map_or(flute, |f| f.neck_top());
    let (outline, mut notes) = cutter_outline(&cutter, big_r, cutter_top)?;

    let shank = if stickout > cutter_top {
        Some(shank_r)
    } else {
        if stickout < cutter_top {
            let what = if form.is_some() {
                "the thread mill's teeth and neck"
            } else {
                "the flute length"
            };
            notes.push(format!(
                "The stickout is shorter than {what}: the shank is not drawn"
            ));
        }
        None
    };
    let holder = holder_sections(tool, &mut notes);

    let d_height = outline
        .iter()
        .find(|p| p[0] >= big_r)
        .map_or(cutter_top, |p| p[1]);
    let mut dims = vec![
        Dimension {
            dim: Dim::Diameter,
            value: 2.0 * big_r,
            span: Span::Across {
                r: big_r,
                h: d_height,
            },
            name: d_name,
            field: d_field,
        },
        Dimension {
            dim: Dim::FluteLength,
            value: flute,
            span: Span::Along {
                h0: 0.0,
                h1: flute,
                rho: big_r,
            },
            name: "Flute length",
            field: "/tool/flute_length",
        },
    ];
    cutter_dims(&cutter, big_r, &mut dims);
    if stickout >= cutter_top {
        dims.push(Dimension {
            dim: Dim::ShankDiameter,
            value: 2.0 * shank_r,
            span: Span::Across {
                r: shank_r,
                h: cutter_top + (stickout - cutter_top) / 2.0,
            },
            name: "Shank diameter",
            field: "/tool/shank_d",
        });
    }
    dims.push(Dimension {
        dim: Dim::Stickout,
        value: stickout,
        span: Span::Along {
            h0: 0.0,
            h1: stickout,
            rho: big_r.max(shank_r),
        },
        name: "Stickout",
        field: "/tool/stickout",
    });

    let height = holder
        .iter()
        .map(|s| s.h1)
        .fold(stickout.max(cutter_top).max(flute), f64::max);
    let radius = holder
        .iter()
        .map(|s| s.r0.max(s.r1))
        .fold(big_r.max(shank_r), f64::max);
    let out = Drawing {
        cutter: outline,
        cutter_top,
        shank,
        stickout,
        holder,
        dims,
        notes,
        height,
        radius,
    };
    if !out.all_finite() {
        return Err("a value is too large to draw".to_owned());
    }
    Ok(out)
}

impl Drawing {
    /// Whether every number of the drawing is finite, its extent above 0.
    fn all_finite(&self) -> bool {
        let span = |s: &Span| -> Vec<f64> {
            match *s {
                Span::Across { r, h } => vec![r, h],
                Span::Along { h0, h1, rho } => vec![h0, h1, rho],
                Span::Angle { apex, a, b } => [apex, a, b].concat(),
                Span::Radius { centre, r } => vec![centre[0], centre[1], r],
            }
        };
        self.cutter.iter().flatten().all(|x| x.is_finite())
            && self.cutter_top.is_finite()
            && self.shank.is_none_or(f64::is_finite)
            && self.stickout.is_finite()
            && self
                .holder
                .iter()
                .all(|s| [s.h0, s.h1, s.r0, s.r1].iter().all(|x| x.is_finite()))
            && self
                .dims
                .iter()
                .all(|d| d.value.is_finite() && span(&d.span).iter().all(|x| x.is_finite()))
            && self.height.is_finite()
            && self.height > 0.0
            && self.radius.is_finite()
            && self.radius > 0.0
    }
}

#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod widget_tests;
