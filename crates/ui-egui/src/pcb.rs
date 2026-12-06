//! The PCB board preset (roadmap M5.9, the PCB workflow): in the stock editor (the setup's, or
//! the job's properties while there is one setup) a folded *PCB board* section takes the
//! board's length, width and thickness and its copper's thickness, and *Use PCB board* fills
//! the stock's size fields with the board and its material with `pcb`. Nothing is sent: the
//! editor's *Apply* does that. The job format has no copper thickness (agreed with the lead:
//! no format change), so it stays with the shell ([`Shell::pcb_copper`]) and only seeds a new
//! profile on a PCB stock: isolation passes (2, overlapping by 40 %) and a bottom
//! [`ISOLATION_BELOW_COPPER`] below the copper, measured from the stock top in the setup's
//! workpiece frame (whichever the origin's z), shown in its fields and editable like any
//! value.
//! Tests: `pcb_tests.rs`.

use crate::Shell;
use crate::theme;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The folded section's label and its button's.
pub const PCB_BOARD: &str = "PCB board";
pub const USE_PCB_BOARD: &str = "Use PCB board";
/// The labels of its fields, in mm.
pub const BOARD_LENGTH: &str = "Board length (mm)";
pub const BOARD_WIDTH: &str = "Board width (mm)";
pub const BOARD_THICKNESS: &str = "Board thickness (mm)";
pub const COPPER_THICKNESS: &str = "Copper thickness (mm)";
/// The usual board: 1.6 mm FR-4 with 35 µm copper (1 oz/ft²).
pub const DEFAULT_THICKNESS: f64 = 1.6;
pub const DEFAULT_COPPER: f64 = 0.035;
/// How far below the copper a new isolation's bottom lies (mm): through it into the board.
pub const ISOLATION_BELOW_COPPER: f64 = 0.05;
/// The isolation passes a new profile on a PCB stock starts with.
pub const ISOLATION_PASSES: u32 = 2;
pub const ISOLATION_OVERLAP: f64 = 0.4;

/// What the preset's fields hold, as typed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Preset {
    pub length: String,
    pub width: String,
    pub thickness: String,
    pub copper: String,
    /// Why the last *Use PCB board* filled nothing.
    pub problem: Option<String>,
}

impl Default for Preset {
    fn default() -> Self {
        Preset {
            length: "100".to_owned(),
            width: "80".to_owned(),
            thickness: DEFAULT_THICKNESS.to_string(),
            copper: DEFAULT_COPPER.to_string(),
            problem: None,
        }
    }
}

/// The board's sizes (length, width, thickness) and copper thickness the preset's fields read
/// as, each finite and above 0, the copper thinner than the board; else why not.
pub(crate) fn read(p: &Preset) -> Result<([f64; 3], f64), String> {
    let num = |label: &str, text: &str| -> Result<f64, String> {
        match text.trim().parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
            _ => Err(format!(
                "{label}: a number above 0, not \"{}\"",
                text.trim()
            )),
        }
    };
    let size = [
        num(BOARD_LENGTH, &p.length)?,
        num(BOARD_WIDTH, &p.width)?,
        num(BOARD_THICKNESS, &p.thickness)?,
    ];
    let copper = num(COPPER_THICKNESS, &p.copper)?;
    if copper >= size[2] {
        return Err(format!(
            "{COPPER_THICKNESS}: {copper} mm is not thinner than the board ({} mm)",
            size[2]
        ));
    }
    Ok((size, copper))
}

/// How deep (mm) a new isolation through copper `copper` mm thick cuts.
pub fn isolation_depth(copper: f64) -> f64 {
    ((copper + ISOLATION_BELOW_COPPER) * 1e6).round() / 1e6
}

/// The bottom of a new isolation through copper `copper` mm thick, in the setup's workpiece
/// frame, where the stock top is at `stock_top` (0 with the origin on the top, the board's
/// thickness with it on the bottom), rounded to 1e-6 mm.
pub fn isolation_bottom(stock_top: f64, copper: f64) -> f64 {
    ((stock_top - isolation_depth(copper)) * 1e6).round() / 1e6
}

/// The stock top of setup `setup` (the job's JSON) in its workpiece frame, read from the job
/// itself so it is never older than the setup: a box stock's top less the WCS origin's height
/// with an identity orientation, `None` otherwise. It mirrors the format's
/// `Setup::stock_top_in_workpiece`, which validation compares an isolation's top with; a test
/// keeps the two the same.
pub(crate) fn stock_top_in_workpiece(setup: &Value) -> Option<f64> {
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    if let Some(o) = setup["wcs"].get("orientation") {
        let rows = o.as_array()?;
        let same = rows.len() == 3
            && rows.iter().zip(identity).all(|(r, i)| {
                r.as_array().is_some_and(|r| {
                    r.len() == 3 && r.iter().zip(i).all(|(v, i)| v.as_f64() == Some(i))
                })
            });
        if !same {
            return None;
        }
    }
    let z = |v: &Value| v.get(2).and_then(Value::as_f64);
    let stock = &setup["stock"]["shape"]["box"];
    let (min, max) = (z(&stock["min"])?, z(&stock["max"])?);
    let origin = &setup["wcs"]["origin"];
    let origin_z = if origin == "stock_top_center" {
        max
    } else if let Some(c) = origin.get("stock_corner") {
        match c["z"].as_str()? {
            "top" => max,
            "bottom" => min,
            _ => return None,
        }
    } else if let Some(p) = origin.get("part_point") {
        z(&p["point"])?
    } else {
        z(origin.get("explicit")?)?
    };
    let top = max - origin_z;
    top.is_finite().then_some(top)
}

/// The template of a new profile on a stock of material `material`, with copper `copper` mm
/// thick known: on a PCB stock, its isolation passes, and its heights with a bottom through
/// the copper below the stock top `stock_top` (workpiece frame) when that is known
/// ([`stock_top_in_workpiece`]); `None` otherwise (the plain profile).
pub(crate) fn profile_template(
    material: &Value,
    copper: Option<f64>,
    stock_top: Option<f64>,
) -> Option<(Value, Option<Value>)> {
    let copper = copper.filter(|_| material == "pcb")?;
    Some((
        json!({ "isolation": { "passes": ISOLATION_PASSES, "overlap": ISOLATION_OVERLAP } }),
        stock_top.map(|t| json!({ "bottom": isolation_bottom(t, copper) })),
    ))
}

impl Shell {
    /// The copper thickness of the last board *Use PCB board* filled in (mm), for new
    /// isolations; `None` before any.
    pub fn pcb_copper(&self) -> Option<f64> {
        self.ws.pcb_copper
    }

    /// The folded *PCB board* section above the stock editor's form `key` (over `source`, with
    /// `fields`): its fields and *Use PCB board*, which fills the form's stock size and
    /// material (form-local, no command).
    pub(crate) fn pcb_preset_ui(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[crate::form::Field],
    ) {
        let mut used = false;
        egui::CollapsingHeader::new(PCB_BOARD)
            .id_salt(("pcb_board", key))
            .default_open(false)
            .show(ui, |ui| {
                theme::hint(
                    ui,
                    "Fills the stock with a board and its material with PCB; the copper's \
                     thickness sets how deep a new isolation (a profile on this stock) cuts.",
                );
                let p = &mut self.ws.pcb;
                for (label, text) in [
                    (BOARD_LENGTH, &mut p.length),
                    (BOARD_WIDTH, &mut p.width),
                    (BOARD_THICKNESS, &mut p.thickness),
                    (COPPER_THICKNESS, &mut p.copper),
                ] {
                    ui.horizontal(|ui| {
                        let name = ui.label(label);
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .desired_width(70.0)
                                .id_salt((key, label)),
                        )
                        .labelled_by(name.id);
                    });
                }
                if let Some(why) = &p.problem {
                    theme::status(ui, theme::Severity::Error, why);
                }
                used = ui
                    .button(USE_PCB_BOARD)
                    .on_hover_text(
                        "Puts the board's size and the PCB material into the stock's fields; \
                         Apply sends them. Runs no command.",
                    )
                    .clicked();
            });
        if used {
            self.use_pcb_board(key, source, fields);
        }
    }

    /// *Use PCB board*: the preset's board into form `key`'s stock size and material, or why
    /// not in the section.
    pub(crate) fn use_pcb_board(
        &mut self,
        key: &str,
        source: &Value,
        fields: &[crate::form::Field],
    ) {
        match read(&self.ws.pcb) {
            Err(why) => self.ws.pcb.problem = Some(why),
            Ok((size, copper)) => {
                self.ws.pcb.problem = None;
                self.ws.pcb_copper = Some(copper);
                let units = self.units();
                let form = self.form_mut(key, source, fields);
                form.values
                    .insert("/stock/shape#".to_owned(), "box".to_owned());
                for (i, s) in size.iter().enumerate() {
                    form.values
                        .insert(format!("/stock/shape/box/size/{i}"), units.num(*s));
                }
                form.values
                    .insert("/stock/material#".to_owned(), "pcb".to_owned());
                self.repaint = true;
            }
        }
    }
}
