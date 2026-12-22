//! The inlay form (M5.40, `crate::inlay`): *Make an inlay plug…* in a flat-bottom V-carving's
//! editor opens it in the inspector. It asks for the glue gap, the plug's floor depth and the
//! margin round the design, with no defaults, says what the plug takes from the pocket (its
//! V-bit and the start depth `Df − glue_gap`, from the pocket's floor depth `Df` where the 3D
//! view shows the setup), and *Add the plug* sends one `job.edit`: the mirrored part, the
//! plug's setup with its clearing pockets, and the plug, one undo step. The job as it would be
//! is checked by `job.validate` first, as any editor's apply is; a problem at one of the
//! plug's three values is marked beside its field.

use super::editor_heading_about;
use crate::Shell;
use crate::form::Field;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::theme;
use crate::workspace::Selection;
use egui::Ui;
use serde_json::Value;
use serde_json::json;

/// The form's key.
pub(crate) const KEY: &str = "new-inlay";
/// The form's buttons.
pub(crate) const ADD: &str = "Add the plug";
pub(crate) const CLOSE: &str = "Close new inlay plug";

/// The form's fields, at the plug's `inlay` values.
fn fields() -> Vec<Field> {
    vec![
        Field::req("Glue gap (mm)", "/glue_gap")
            .hint("Room for glue between the plug's face and the pocket's floor")
            .tooltip(
                "Above 0 and below the pocket's floor depth. The plug carves from the start \
                 depth (the pocket's floor depth less this), so that turned over into the \
                 pocket its walls meet the pocket's and its face stays this far above the \
                 floor.",
            ),
        Field::req("Plug depth (mm)", "/depth")
            .hint("The plug's flat floor below its board's top")
            .tooltip(
                "The depth the plug's background is cleared to, at least the glue gap deeper \
                 than the start depth, so that the plug's board stays clear of the pocket's \
                 when the walls meet.",
            ),
        Field::req("Margin (mm)", "/margin")
            .hint("How far round the design the plug's background is carved")
            .tooltip(
                "Above 0: the plug's regions are the design grown by this, less the design. \
                 The plug's board is cut free along it before gluing.",
            ),
    ]
}

impl Shell {
    /// The inlay form of the carving `pocket` (module docs).
    pub(super) fn new_inlay_editor(&mut self, ui: &mut Ui, pocket: &str) {
        let Some(j) = &self.ws.job else { return };
        let job = j.job.clone();
        let Some((s, o)) = j.find_op(pocket) else {
            return;
        };
        let op = j.ops(s).get(o).cloned().unwrap_or_default();
        editor_heading_about(
            ui,
            Icon::Vcarve,
            &format!("New inlay plug of {pocket}"),
            Some(
                "The plug carves the design mirrored on a board of its own, to be turned over \
                 and glued into this pocket",
            ),
        );
        if let Err(why) = crate::inlay::can_be_pocket(&job, pocket) {
            theme::status(ui, theme::Severity::Warning, why);
            return;
        }
        // What the plug takes from the pocket, and where it lands.
        let bit = op["tool"].as_str().unwrap_or_default().to_owned();
        let top = self.op_context(s, &bit).stock_top;
        let df = top
            .zip(op["heights"]["bottom"].as_f64())
            .map(|(t, b)| t - b);
        let gap = self
            .ws
            .forms
            .get(KEY)
            .and_then(|f| f.values.get("/glue_gap"))
            .and_then(|v| v.trim().parse::<f64>().ok());
        let units = self.units();
        let start = match (df, gap) {
            (Some(df), Some(g)) => format!(
                "; the plug's start depth: {} less the glue gap {} = {}",
                units.len(df),
                units.len(g),
                units.len(df - g)
            ),
            (Some(df), None) => format!(
                "; the plug's start depth: {} less the glue gap",
                units.len(df)
            ),
            _ => "; the start depth is its floor depth less the glue gap (show the setup in the \
                  3D view to see it)"
                .to_owned(),
        };
        theme::hint(
            ui,
            format!(
                "From the pocket: the V-bit {bit}, its floor depth{}{start}.",
                df.map_or_else(String::new, |d| format!(" {}", units.len(d)))
            ),
        );
        theme::hint(
            ui,
            "The plug's board is a copy of this setup's stock, and the design is placed on it \
             mirrored about the stock's middle across x, so the plug lands where the pocket is. \
             The mirrored part keeps that placement: a plug board made another size later does \
             not move it.",
        );
        let fields = fields();
        let source = json!({});
        let (built, close) = self.form_ui_with(
            ui,
            KEY,
            &source,
            &fields,
            &super::Place::Params,
            ADD,
            Some(CLOSE),
        );
        if close {
            self.ws.forms.remove(KEY);
            self.select(Selection::Op(pocket.to_owned()));
            return;
        }
        let Some(values) = built else { return };
        let num = |k: &str| values[k].as_f64().unwrap_or(f64::NAN);
        let v = crate::inlay::Values {
            glue_gap: num("glue_gap"),
            depth: num("depth"),
            margin: num("margin"),
        };
        let planned = match crate::inlay::plan(&job, pocket, &v) {
            Ok(p) => p,
            Err(why) => {
                self.msgs.push(
                    pathcraft_engine::Severity::Error,
                    crate::messages::code::INVALID_FIELD,
                    format!("{why}; nothing was sent"),
                    None,
                    None,
                );
                return;
            }
        };
        // The job as the edit leaves it, checked with the plug's values marked at their fields.
        let mut after = job.clone();
        for p in &planned.patch {
            let list = p["path"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches("/-")
                .trim_start_matches('/');
            if let Some(a) = after.get_mut(list).and_then(Value::as_array_mut) {
                a.push(p["value"].clone());
            }
        }
        let base = format!(
            "/setups/{}/operations/{}/kind/vcarve/inlay",
            planned.at.0, planned.at.1
        );
        if !self.validated_in(KEY, &fields, after, &base) {
            return;
        }
        self.begin(Scope::Edit(KEY.to_owned()));
        let p = json!({
            "patch": planned.patch,
            "summary": format!("make the inlay plug {} of {pocket}", planned.plug),
        });
        if self.edit("job.edit", p).is_some() {
            self.ws.forms.remove(KEY);
            self.select(Selection::Op(planned.plug));
        }
    }
}
