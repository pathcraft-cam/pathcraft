//! The defaults of a new job (M2i.12, D120): where a new setup's coordinate origin goes on the
//! stock, the margin *Fit to part* starts with, and whether PathCraft opens the last job at
//! start.
//!
//! They are members of the preferences' `new_job` object (additive keys of
//! `pathcraft.prefs/1`; a file without them gives none): `"origin"`, in the job format's
//! encoding of `wcs.origin` but only its forms on the stock (`{"stock_corner": {"x": "min" |
//! "max", "y": "min" | "max", "z": "top" | "bottom"}}` or `"stock_top_center"`: a part's point
//! or an explicit one belongs to a job, not to every job); `"fit_margin"`, mm; `"open_last"`,
//! true or false. A value that is not what its member holds is a start-up notice and that
//! default is not set.
//!
//! * **Origin.** A new setup's editor starts with it, the field saying "from your preferences"
//!   while it keeps it; *Add* writes it into the job, which holds it from then on. Without it
//!   the origin is asked for, as before. An existing setup never changes with it.
//! * **Fit margin.** Every stock editor's *Fit to part* margin starts with it, in the display
//!   units (0 without it), until *Fit to part* uses one: the margin last used then starts
//!   every stock editor's for the rest of the session (M2l.5), so a new setup's margin stays
//!   once it is added. The margin is the form's own: the job keeps only the box it gives.
//! * **Open the last job.** At start, once the recent files are read, the newest job among them
//!   opens through the usual `job.open`, unless a job is open already; a file that is gone is
//!   the usual open error, and the start screen stays.

use crate::units::Units;
use serde_json::Value;
use serde_json::json;

/// The largest Fit margin kept, mm.
pub const MAX_MARGIN_MM: f64 = 1000.0;

/// The dialog's fields, by their accessibility labels (the margin's unit follows).
pub const ORIGIN: &str = "Default origin";
pub const FIT_MARGIN: &str = "Default Fit margin";
pub const OPEN_LAST: &str = "Open the last job at start";

/// The origin's choice that sets none.
pub const ASKED: &str = "None: chosen in each setup";

/// Where a new setup's origin goes on the stock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginPref {
    /// The middle of the stock's top.
    TopCenter,
    /// A corner of the stock: `x` "min" or "max", `y` "min" or "max", `z` "top" or "bottom".
    Corner {
        x: &'static str,
        y: &'static str,
        z: &'static str,
    },
}

impl OriginPref {
    /// Every origin offered, the top centre first, then the corners top first.
    pub fn all() -> Vec<OriginPref> {
        let mut out = vec![OriginPref::TopCenter];
        for z in ["top", "bottom"] {
            for y in ["min", "max"] {
                for x in ["min", "max"] {
                    out.push(OriginPref::Corner { x, y, z });
                }
            }
        }
        out
    }

    /// As the job format writes it (`wcs.origin`).
    pub fn to_value(self) -> Value {
        match self {
            OriginPref::TopCenter => json!("stock_top_center"),
            OriginPref::Corner { x, y, z } => {
                json!({ "stock_corner": { "x": x, "y": y, "z": z } })
            }
        }
    }

    pub fn from_value(v: &Value) -> Option<OriginPref> {
        OriginPref::all().into_iter().find(|o| o.to_value() == *v)
    }

    /// The dialog's choice value.
    pub fn key(self) -> String {
        match self {
            OriginPref::TopCenter => "stock_top_center".to_owned(),
            OriginPref::Corner { x, y, z } => format!("stock_corner:{x}:{y}:{z}"),
        }
    }

    pub fn of_key(key: &str) -> Option<OriginPref> {
        OriginPref::all().into_iter().find(|o| o.key() == key)
    }

    /// Its words in the dialog.
    pub fn text(self) -> String {
        match self {
            OriginPref::TopCenter => crate::labels::ORIGIN.text("stock_top_center").to_owned(),
            OriginPref::Corner { x, y, z } => {
                format!("Stock {}", crate::labels::corner(x, y, z))
            }
        }
    }
}

/// Whether `x` is a Fit margin in mm.
pub fn margin_ok(x: f64) -> bool {
    x.is_finite() && (0.0..=MAX_MARGIN_MM).contains(&x)
}

/// The margin typed in the dialog, in `units`, as mm; empty is none.
pub fn read_margin(text: &str, units: Units) -> Result<Option<f64>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let mm = t
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .map(|x| units.to_mm(x));
    match mm {
        Some(m) if margin_ok(m) => Ok(Some(m)),
        _ => Err(format!(
            "The default Fit margin must be a number of at least 0 and at most {}",
            units.len(MAX_MARGIN_MM)
        )),
    }
}

/// Where the shell keeps the Fit margin of the preferences, for the forms (in the context's
/// temporary data, written every frame).
fn margin_id() -> egui::Id {
    egui::Id::unique("pathcraft_prefs_fit_margin")
}

/// Puts the preferences' Fit margin (mm) where the forms read it.
pub(crate) fn set_margin(ctx: &egui::Context, mm: Option<f64>) {
    ctx.data_mut(|d| d.insert_temp(margin_id(), mm.unwrap_or(0.0)));
}

/// Where the shell keeps the margin *Fit to part* last used in this session (M2l.5).
fn last_margin_id() -> egui::Id {
    egui::Id::unique("pathcraft_last_fit_margin")
}

/// Keeps `mm` as the margin *Fit to part* last used: every stock editor starts with it from
/// now on in this session.
pub(crate) fn set_last_margin(ctx: &egui::Context, mm: f64) {
    ctx.data_mut(|d| d.insert_temp(last_margin_id(), mm));
}

/// The margin *Fit to part* starts with, mm: the one last used in this session, else the
/// preferences' (0 without a preference).
pub(crate) fn margin(ctx: &egui::Context) -> f64 {
    ctx.data(|d| {
        d.get_temp::<f64>(last_margin_id())
            .or_else(|| d.get_temp::<f64>(margin_id()))
            .unwrap_or(0.0)
    })
}

#[cfg(test)]
mod tests;
