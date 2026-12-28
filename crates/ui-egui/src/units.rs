//! Display units (M2c.5, architecture §3 and §9.1): lengths shown and typed in millimetres (the
//! default) or in inches, as a preference ([`crate::prefs`]). This module is the one place a
//! length is converted or formatted for display.
//!
//! The job, every command's parameters and results, the IR and the G-code stay in mm. The
//! preference changes what the shell shows and how it reads what is typed, never what it sends,
//! except by the exact conversion of a typed value: 1 in = [`MM_PER_INCH`] mm, a typed inch
//! value × 25.4 as an `f64`, unrounded. Rounding is for display only: three decimals in mm
//! ([`crate::status_bar::mm`]), four in inches ([`INCH_DECIMALS`]: 0.0001 in = 0.00254 mm, finer
//! than the three decimals of mm), trailing zeros trimmed. Nor does it change the program's
//! units (G20/G21), which are the machine's dialect setting.
//!
//! Feeds follow the lengths (mm/min, in/min); spindle speeds, angles, counts and fractions of the
//! tool diameter do not change.
//!
//! A form shows a value it loaded rounded, so it keeps the exact number with the text it showed:
//! a field whose text is untouched sends the value it was loaded with, exactly, and is no change
//! (`crate::form`). What a form shows is in the units it was loaded in, which are the ones its
//! fields' labels name: [`localise`] rewrites the labels (`Cut feed (mm/min)` → `Cut feed
//! (in/min)`) and the second unit of a field ([`crate::form::Also`]), and the form converts by
//! the unit its label names ([`to_mm_factor`]), so what is shown and what is read never
//! disagree. A form with unsaved edits keeps its units: the preference does not change while an
//! editor has some (the dialog says so).
//!
//! The engine's own texts (a validator's or the verifier's message) are its output and stay in
//! mm; the shell's texts around them say their unit.

use crate::form::Field;
use crate::form::Kind;
use crate::theme;

/// Millimetres in an inch, exactly (the international inch).
pub const MM_PER_INCH: f64 = 25.4;

/// The decimals of a length shown in inches.
pub const INCH_DECIMALS: usize = 4;

/// The decimals of a length shown in mm.
pub const MM_DECIMALS: usize = 3;

/// The units lengths are shown and typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Units {
    #[default]
    Mm,
    Inch,
}

impl Units {
    pub const ALL: [Units; 2] = [Units::Mm, Units::Inch];

    /// Its value in the preferences (`"mm"`, `"inch"`: the job format's words for a file's
    /// units).
    pub fn key(self) -> &'static str {
        match self {
            Units::Mm => "mm",
            Units::Inch => "inch",
        }
    }

    /// The units of a preferences value; `None` for any other.
    pub fn of_key(key: &str) -> Option<Units> {
        Units::ALL.into_iter().find(|u| u.key() == key)
    }

    /// Its words in the Preferences dialog.
    pub fn text(self) -> &'static str {
        match self {
            Units::Mm => "Millimetres",
            Units::Inch => "Inches",
        }
    }

    /// The unit of a length: `mm`, `in`.
    pub fn length(self) -> &'static str {
        match self {
            Units::Mm => "mm",
            Units::Inch => "in",
        }
    }

    /// The unit of a feed: `mm/min`, `in/min`.
    pub fn feed(self) -> &'static str {
        match self {
            Units::Mm => "mm/min",
            Units::Inch => "in/min",
        }
    }

    /// A length in mm in these units, unrounded.
    pub fn from_mm(self, mm: f64) -> f64 {
        match self {
            Units::Mm => mm,
            Units::Inch => mm / MM_PER_INCH,
        }
    }

    /// A length in these units in mm, exactly as `f64` arithmetic gives it (× 25.4), unrounded.
    pub fn to_mm(self, shown: f64) -> f64 {
        match self {
            Units::Mm => shown,
            Units::Inch => shown * MM_PER_INCH,
        }
    }

    /// A length (or a feed) in mm as a short number in these units, without its unit: three
    /// decimals in mm, four in inches, trailing zeros trimmed (`4`, `0.1575`).
    pub fn num(self, mm: f64) -> String {
        match self {
            Units::Mm => trimmed(mm, MM_DECIMALS),
            Units::Inch => trimmed(self.from_mm(mm), INCH_DECIMALS),
        }
    }

    /// A length in mm with its unit: `4 mm`, `0.1575 in`.
    pub fn len(self, mm: f64) -> String {
        format!("{} {}", self.num(mm), self.length())
    }

    /// A feed in mm/min with its unit: `1000 mm/min`, `39.3701 in/min`.
    pub fn feed_text(self, mm_per_min: f64) -> String {
        format!("{} {}", self.num(mm_per_min), self.feed())
    }

    /// A unit as these units show it: `mm` and `mm/min` in inches are `in` and `in/min`; every
    /// other unit (rpm, deg, × Ø) is itself.
    pub fn unit(self, mm_unit: &str) -> &str {
        match (self, mm_unit) {
            (Units::Inch, "mm") => "in",
            (Units::Inch, "mm/min") => "in/min",
            (_, u) => u,
        }
    }

    /// A label whose trailing unit is a length's or a feed's, in these units: `Cut feed
    /// (mm/min)` → `Cut feed (in/min)`. Any other label is itself.
    pub fn label(self, label: &str) -> String {
        match theme::split_unit(label) {
            (name, Some(u)) if self.unit(u) != u => format!("{name} ({})", self.unit(u)),
            _ => label.to_owned(),
        }
    }
}

/// How many mm one of the unit `shown` is, for a unit a form converts: `in` and `in/min` 25.4,
/// `mm` and `mm/min` 1; `None` for a unit that is no length or feed (rpm, deg, × Ø) or none.
pub fn to_mm_factor(shown: Option<&str>) -> Option<f64> {
    match shown? {
        "in" | "in/min" => Some(MM_PER_INCH),
        "mm" | "mm/min" => Some(1.0),
        _ => None,
    }
}

/// `x` with at most `decimals` decimals, no trailing zeros, no `-0`; a non-finite `x` as Rust
/// writes it.
pub fn trimmed(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    let s = format!("{x:.decimals$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s.as_str()
    };
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// `fields` as `units` show them: each length's and feed's label in its unit
/// ([`Units::label`]), and a second unit ([`crate::form::Also`]) converted to match, in
/// sections, variants, groups and lists too. In mm the fields are themselves.
pub(crate) fn localise(fields: &[Field], units: Units) -> Vec<Field> {
    if units == Units::Mm {
        return fields.to_vec();
    }
    fields
        .iter()
        .map(|f| {
            let mut f = f.clone();
            let own = theme::split_unit(&f.label).1.map(str::to_owned);
            if let Some(a) = f.also.as_mut() {
                // The second value is the shown value × the factor: in the field's own unit
                // and the second's, both as shown.
                let k = |u: Option<&str>| match to_mm_factor(u) {
                    Some(_) => units.to_mm(1.0),
                    None => 1.0,
                };
                a.factor = a.factor * k(own.as_deref()) / k(Some(a.unit));
                a.unit = units.unit(a.unit);
            }
            if !f.own_unit {
                f.label = units.label(&f.label);
            }
            match &mut f.kind {
                Kind::Section { fields, .. }
                | Kind::Group { fields, .. }
                | Kind::WordOr { fields, .. }
                | Kind::List { fields, .. } => *fields = localise(fields, units),
                Kind::Variant { variants, .. } | Kind::Tagged { variants, .. } => {
                    for v in variants.iter_mut() {
                        v.fields = localise(&v.fields, units);
                    }
                }
                _ => {}
            }
            f
        })
        .collect()
}

/// Where the shell keeps the display units for drawing code without the shell (the 3D view's
/// legend), in the context's temporary data, written every frame.
fn units_id() -> egui::Id {
    egui::Id::unique("pathcraft_display_units")
}

/// Writes the display units for [`of`] (every frame, before anything is drawn).
pub(crate) fn set(ctx: &egui::Context, units: Units) {
    ctx.data_mut(|d| d.insert_temp(units_id(), units));
}

/// The display units, as the shell set them this frame (mm before it did).
pub(crate) fn of(ctx: &egui::Context) -> Units {
    ctx.data(|d| d.get_temp::<Units>(units_id()).unwrap_or_default())
}

#[cfg(test)]
mod inch_tests;
#[cfg(test)]
mod tests;
