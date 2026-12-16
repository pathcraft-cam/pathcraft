//! The tool drawing beside a tool's form (M2i.4): the drawing follows the form's values as
//! they are typed, before they are applied, and a field and its dimension light up together.

use super::drawing;
use super::widget;
use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::theme;
use crate::units::Units;
use egui::Ui;
use pathcraft_tool::Tool;
use serde_json::Value;
use serde_json::json;

/// Whether the drawing shows the field at `key` of a tool entry: the cutter's values, the
/// measured diameter, the lengths and the holder.
fn drawn(key: &str) -> bool {
    [
        "/tool/cutter",
        "/tool/measured_d",
        "/tool/flute_length",
        "/tool/shank_d",
        "/tool/stickout",
        "/tool/holder",
    ]
    .iter()
    .any(|p| key.starts_with(p))
}

/// The tool the form `form` of a tool entry (fields `fields`) holds right now, applied or not,
/// or why it holds none: the first field the drawing shows that is empty or does not read, by
/// its label.
/// The values the drawing does not show (the T number, the flutes, the gauge length) need not
/// be there.
pub(crate) fn tool_of(form: &Form, fields: &[Field]) -> Result<Tool, String> {
    // On a copy: building notes the fields' problems, which are the editor's to show when the
    // user leaves a field or applies.
    let mut probe = form.clone();
    let built = probe.build_all(fields);
    // The field says what is wrong with its value (not a number, out of range), in its own
    // words under it; here, only which field it is.
    if let Some((key, problem)) = probe.problems.iter().find(|(key, _)| drawn(key)) {
        let label = problem
            .split_once(": ")
            .map_or("a value", |(label, _)| label);
        let name = theme::split_unit(label).0;
        return Err(if probe.missing.contains_key(key) {
            format!("{name} is not filled in")
        } else {
            format!("{name} cannot be used as it is (see the field)")
        });
    }
    let mut tool = built.get("tool").cloned().unwrap_or_else(|| json!({}));
    if let Some(t) = tool.as_object_mut() {
        let stickout = t.get("stickout").cloned().unwrap_or_else(|| json!(1.0));
        for (name, value) in [
            ("number", json!(1)),
            ("name", json!("")),
            ("flutes", json!(1)),
            ("center_cutting", json!(false)),
            ("gauge_length", stickout),
        ] {
            t.entry(name).or_insert(value);
        }
    }
    serde_json::from_value::<Tool>(tool).map_err(|e| format!("the tool's values do not read: {e}"))
}

/// The drawing of the tool in `form` (fields `fields`), from the form's values as they stand:
/// the dimension of the field under the pointer (or with the keyboard focus) highlighted, and
/// the field of the dimension under the pointer highlighted in the form.
pub(crate) fn drawing_ui(ui: &mut Ui, form: &mut Form, fields: &[Field], units: Units) {
    let drawing = tool_of(form, fields).and_then(|t| drawing(&t));
    let lit = form.hover.clone();
    let shown = widget::show(ui, &drawing, units, lit.as_deref());
    form.lit = shown.hovered.map(str::to_owned);
}

impl Shell {
    /// [`drawing_ui`] for the form `key` of the job's editors (over `source`), above the form.
    pub(crate) fn tool_drawing_ui(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
    ) {
        let units = self.units();
        let form = self.form_mut(key, source, fields);
        drawing_ui(ui, form, fields, units);
    }

    /// The field of form `key` that is highlighted and the one whose dimension is.
    #[cfg(test)]
    pub fn form_link(&self, key: &str) -> (Option<&str>, Option<&str>) {
        let form = self.ws.forms.get(key);
        (
            form.and_then(|f| f.lit.as_deref()),
            form.and_then(|f| f.hover.as_deref()),
        )
    }
}
