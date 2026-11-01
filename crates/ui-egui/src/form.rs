//! Editor forms: fields over a JSON value of the open job (an operation, a setup, a tool, a
//! part), edited as text and turned back into JSON only when the user applies them.
//!
//! A form knows the shape of what it edits (which pointer holds a number, which an enum), not
//! what the values mean: every check of meaning is the job model's, run by the engine when the
//! edit arrives as a command (architecture §9.1: no CAM logic in the UI). A field the form
//! cannot read as its type (`abc` for a length, `inf`, a missing required value) is an error
//! shown beside it, and nothing is sent.
//!
//! Field state is keyed by the JSON pointer the value lands at, so every key is unique within a
//! form. A variant's choice is kept under its pointer with `#` appended, as is a group's switch.
//!
//! Fields are drawn with the theme ([`crate::theme::field_row`]): the label in a column on the
//! left, the unit after the field, the hint or the error under it. A [`Kind::Section`] groups
//! fields under a title, or under a collapsed "Advanced" header; it adds no level to the
//! value, so grouping never changes what a form reads or writes.
//!
//! Click-to-locate (the Messages tab, M2b.3): [`Form::locate`] finds the field a pointer of the
//! engine names, marks it with the message and focuses it when the form is next drawn. A
//! section adds no pointer level, so a field in one is found like any other; a collapsed
//! "Advanced" section holding it opens, as it does for an error.

use crate::theme;
use crate::theme::FieldRow;
use egui::Ui;
use serde_json::Map;
use serde_json::Value;
use std::collections::BTreeMap;

/// What a field edits.
#[derive(Debug, Clone)]
pub(crate) enum Kind {
    /// A finite number. Not required: an empty field leaves the value out (its default).
    Num {
        required: bool,
    },
    /// A whole number ≥ 0.
    Int {
        required: bool,
    },
    Text {
        required: bool,
    },
    Bool,
    /// One of these strings (a unit enum, or an id from the job).
    Choice(Vec<String>),
    /// Indices: `0, 2, 5`.
    IntList,
    /// `n` numbers in an array (a point). Not required: all empty leaves it out.
    Nums {
        n: usize,
        required: bool,
    },
    /// A rows × cols matrix, identity where the value is absent.
    Rows {
        rows: usize,
        cols: usize,
    },
    /// An externally tagged enum: `"name"` for a unit variant, `{"name": body}` otherwise. With
    /// `optional`, the choice `none` leaves the value out.
    Variant {
        optional: bool,
        variants: Vec<Variant>,
    },
    /// An internally tagged enum: an object whose `tag` member names the variant, the variant's
    /// fields beside it (pointers relative to the object).
    Tagged {
        tag: String,
        variants: Vec<Variant>,
    },
    /// An object of fields; with `optional`, a switch leaves the whole object out.
    Group {
        optional: bool,
        fields: Vec<Field>,
    },
    /// Fields shown together: a titled group, or with `advanced` a collapsed "Advanced"
    /// section (opened while a field in it has an error). The fields' pointers are relative to
    /// the section's parent; the section itself has no pointer and no value.
    Section {
        title: String,
        advanced: bool,
        fields: Vec<Field>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Variant {
    pub name: String,
    /// The body's fields, pointers relative to the body (`""`: the body itself, a newtype).
    /// Empty: a unit variant, written as the bare name.
    pub fields: Vec<Field>,
}

impl Variant {
    pub fn unit(name: &str) -> Self {
        Variant {
            name: name.to_owned(),
            fields: Vec::new(),
        }
    }

    pub fn with(name: &str, fields: Vec<Field>) -> Self {
        Variant {
            name: name.to_owned(),
            fields,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Field {
    /// The accessibility label of the widget; shown without a trailing unit, which goes after
    /// the field (`"Cut feed (mm/min)"`: "Cut feed", then "mm/min"; [`theme::split_unit`]).
    pub label: String,
    /// Relative JSON pointer (`/heights/bottom`).
    pub ptr: String,
    pub kind: Kind,
    /// One line under the field: what it means.
    pub hint: Option<String>,
    /// More on hovering its label.
    pub tooltip: Option<String>,
}

impl Field {
    pub fn new(label: &str, ptr: &str, kind: Kind) -> Self {
        Field {
            label: label.to_owned(),
            ptr: ptr.to_owned(),
            kind,
            hint: None,
            tooltip: None,
        }
    }

    /// Fields under a title ([`Kind::Section`]).
    pub fn section(title: &str, fields: Vec<Field>) -> Self {
        Field::new(
            title,
            "",
            Kind::Section {
                title: title.to_owned(),
                advanced: false,
                fields,
            },
        )
    }

    /// Fields under a collapsed "Advanced" header ([`Kind::Section`]).
    // The editors put their fields under Advanced and give them tooltips from M2b.4 on.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn advanced(fields: Vec<Field>) -> Self {
        Field::new(
            "Advanced",
            "",
            Kind::Section {
                title: "Advanced".to_owned(),
                advanced: true,
                fields,
            },
        )
    }

    /// With a one-line hint under the field.
    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.to_owned());
        self
    }

    /// With a tooltip on its label.
    // The editors put their fields under Advanced and give them tooltips from M2b.4 on.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn tooltip(mut self, tooltip: &str) -> Self {
        self.tooltip = Some(tooltip.to_owned());
        self
    }

    /// An optional number.
    pub fn num(label: &str, ptr: &str) -> Self {
        Field::new(label, ptr, Kind::Num { required: false })
    }

    /// A required number.
    pub fn req(label: &str, ptr: &str) -> Self {
        Field::new(label, ptr, Kind::Num { required: true })
    }

    /// A choice whose value has a default in the job format: `default` leaves it out.
    pub fn choice_or_default(label: &str, ptr: &str, options: &[&str]) -> Self {
        let mut o = vec![String::new()];
        o.extend(options.iter().map(|s| (*s).to_owned()));
        Field::new(label, ptr, Kind::Choice(o))
    }

    pub fn choice(label: &str, ptr: &str, options: &[&str]) -> Self {
        Field::new(
            label,
            ptr,
            Kind::Choice(options.iter().map(|s| (*s).to_owned()).collect()),
        )
    }
}

/// The state of one open form.
#[derive(Debug, Clone, Default)]
pub(crate) struct Form {
    /// The value the fields were loaded from; a change of it (an undo, another command)
    /// reloads them.
    pub source: Value,
    pub values: BTreeMap<String, String>,
    /// Problems by field key, shown beside the field.
    pub errors: BTreeMap<String, String>,
    /// The same problems with the field labels, in form order: (field key, problem).
    pub problems: Vec<(String, String)>,
    /// The field to focus and scroll to when it is next drawn ([`Form::locate`]).
    pub focus: Option<String>,
    /// The field focused last (for tests and `ui.state`).
    pub focused: Option<String>,
}

impl Form {
    pub fn load(fields: &[Field], source: &Value) -> Form {
        let mut f = Form {
            source: source.clone(),
            ..Form::default()
        };
        for field in fields {
            f.load_field(field, "", source);
        }
        f
    }

    fn load_field(&mut self, field: &Field, base: &str, root: &Value) {
        let key = format!("{base}{}", field.ptr);
        let v = root.pointer(&key);
        match &field.kind {
            Kind::Num { .. } | Kind::Int { .. } => {
                self.values
                    .insert(key, v.map(number_text).unwrap_or_default());
            }
            Kind::Text { .. } | Kind::Choice(_) => {
                let s = v.and_then(Value::as_str).unwrap_or_default().to_owned();
                self.values.insert(key, s);
            }
            Kind::Bool => {
                let b = v.and_then(Value::as_bool).unwrap_or(false);
                self.values.insert(key, b.to_string());
            }
            Kind::IntList => {
                let s = v
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(number_text).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                self.values.insert(key, s);
            }
            Kind::Nums { n, .. } => {
                for i in 0..*n {
                    let s = v
                        .and_then(|a| a.get(i))
                        .map(number_text)
                        .unwrap_or_default();
                    self.values.insert(format!("{key}/{i}"), s);
                }
            }
            Kind::Rows { rows, cols } => {
                for r in 0..*rows {
                    for c in 0..*cols {
                        let s = match v {
                            Some(m) => m
                                .get(r)
                                .and_then(|row| row.get(c))
                                .map(number_text)
                                .unwrap_or_default(),
                            None => if r == c { "1" } else { "0" }.to_owned(),
                        };
                        self.values.insert(format!("{key}/{r}/{c}"), s);
                    }
                }
            }
            Kind::Variant { optional, variants } => {
                let chosen = match v {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Object(m)) => m.keys().next().cloned().unwrap_or_default(),
                    _ if *optional => String::new(),
                    _ => variants.first().map(|v| v.name.clone()).unwrap_or_default(),
                };
                self.values.insert(format!("{key}#"), chosen);
                for var in variants {
                    let vbase = format!("{key}/{}", escape(&var.name));
                    for sub in &var.fields {
                        self.load_field(sub, &vbase, root);
                    }
                }
            }
            Kind::Tagged { tag, variants } => {
                let chosen = v
                    .and_then(|o| o.get(tag.as_str()))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| variants.first().map(|v| v.name.clone()))
                    .unwrap_or_default();
                self.values.insert(format!("{key}#"), chosen);
                for var in variants {
                    for sub in &var.fields {
                        self.load_field(sub, &key, root);
                    }
                }
            }
            Kind::Group { fields, .. } => {
                self.values
                    .insert(format!("{key}#"), v.is_some().to_string());
                for sub in fields {
                    self.load_field(sub, &key, root);
                }
            }
            Kind::Section { fields, .. } => {
                for sub in fields {
                    self.load_field(sub, base, root);
                }
            }
        }
    }

    /// The edited value: the source with every field written in. `None` when a field does not
    /// read as its type; the problems are then in `errors`.
    pub fn build(&mut self, fields: &[Field]) -> Option<Value> {
        self.errors.clear();
        self.problems.clear();
        let mut out = self.source.clone();
        for field in fields {
            self.build_field(field, "", &mut out);
        }
        self.errors.is_empty().then_some(out)
    }

    fn text(&self, key: &str) -> &str {
        self.values.get(key).map(|s| s.trim()).unwrap_or_default()
    }

    fn build_field(&mut self, field: &Field, base: &str, out: &mut Value) {
        let key = format!("{base}{}", field.ptr);
        let s = self.text(&key).to_owned();
        match &field.kind {
            Kind::Num { required } => match (s.is_empty(), required) {
                (true, true) => self.fail(&field.label, &key, "required"),
                (true, false) => remove(out, &key),
                (false, _) => match parse_num(&s) {
                    Ok(n) => set(out, &key, n),
                    Err(e) => self.fail(&field.label, &key, &e),
                },
            },
            Kind::Int { required } => match (s.is_empty(), required) {
                (true, true) => self.fail(&field.label, &key, "required"),
                (true, false) => remove(out, &key),
                (false, _) => match s.parse::<u32>() {
                    Ok(n) => set(out, &key, Value::from(n)),
                    Err(_) => {
                        self.fail(&field.label, &key, &format!("not a whole number ≥ 0: {s}"))
                    }
                },
            },
            Kind::Text { required } => match (s.is_empty(), required) {
                (true, true) => self.fail(&field.label, &key, "required"),
                // An empty optional text stays empty where the value is written out (a name),
                // and absent where it was absent.
                (true, false) => {
                    if out.pointer(&key).is_some() {
                        set(out, &key, Value::String(String::new()));
                    }
                }
                (false, _) => set(out, &key, Value::String(s)),
            },
            Kind::Bool => set(out, &key, Value::Bool(s == "true")),
            Kind::Choice(options) => {
                if s.is_empty() && options.iter().any(String::is_empty) {
                    remove(out, &key);
                } else if options.contains(&s) {
                    set(out, &key, Value::String(s));
                } else {
                    self.fail(&field.label, &key, "choose one");
                }
            }
            Kind::IntList => {
                let mut list = Vec::new();
                for part in s.split([',', ' ']).filter(|p| !p.is_empty()) {
                    match part.parse::<u32>() {
                        Ok(n) => list.push(Value::from(n)),
                        Err(_) => {
                            return self.fail(
                                &field.label,
                                &key,
                                &format!("not a whole number ≥ 0: {part}"),
                            );
                        }
                    }
                }
                set(out, &key, Value::Array(list));
            }
            Kind::Nums { n, required } => {
                let texts: Vec<String> = (0..*n)
                    .map(|i| self.text(&format!("{key}/{i}")).to_owned())
                    .collect();
                if texts.iter().all(String::is_empty) && !required {
                    return remove(out, &key);
                }
                let mut nums = Vec::new();
                for (i, t) in texts.iter().enumerate() {
                    match parse_num(t) {
                        Ok(v) => nums.push(v),
                        Err(e) => self.fail(&field.label, &format!("{key}/{i}"), &e),
                    }
                }
                if nums.len() == *n {
                    set(out, &key, Value::Array(nums));
                }
            }
            Kind::Rows { rows, cols } => {
                let mut m = Vec::new();
                for r in 0..*rows {
                    let mut row = Vec::new();
                    for c in 0..*cols {
                        let k = format!("{key}/{r}/{c}");
                        match parse_num(self.text(&k)) {
                            Ok(v) => row.push(v),
                            Err(e) => self.fail(&field.label, &k, &e),
                        }
                    }
                    m.push(Value::Array(row));
                }
                set(out, &key, Value::Array(m));
            }
            Kind::Variant { variants, .. } => {
                let chosen = self.text(&format!("{key}#")).to_owned();
                let Some(var) = variants.iter().find(|v| v.name == chosen) else {
                    return remove(out, &key);
                };
                if var.fields.is_empty() {
                    return set(out, &key, Value::String(var.name.clone()));
                }
                // Keep the body when the variant stays, so fields this form does not show
                // survive; a new variant starts empty.
                let body = match out.pointer(&key) {
                    Some(Value::Object(m)) if m.contains_key(&var.name) => {
                        m.get(&var.name).cloned().unwrap_or(Value::Null)
                    }
                    _ => Value::Object(Map::new()),
                };
                let mut tagged = Map::new();
                tagged.insert(var.name.clone(), body);
                set(out, &key, Value::Object(tagged));
                let vbase = format!("{key}/{}", escape(&var.name));
                for sub in &var.fields {
                    self.build_field(sub, &vbase, out);
                }
            }
            Kind::Tagged { tag, variants } => {
                let chosen = self.text(&format!("{key}#")).to_owned();
                let Some(var) = variants.iter().find(|v| v.name == chosen) else {
                    return self.fail(&field.label, &format!("{key}#"), "choose one");
                };
                let same = out
                    .pointer(&key)
                    .and_then(|o| o.get(tag.as_str()))
                    .is_some_and(|t| *t == chosen);
                if !same {
                    let mut m = Map::new();
                    m.insert(tag.clone(), Value::String(chosen));
                    set(out, &key, Value::Object(m));
                }
                for sub in &var.fields {
                    self.build_field(sub, &key, out);
                }
            }
            Kind::Group { optional, fields } => {
                if *optional && self.text(&format!("{key}#")) != "true" {
                    return remove(out, &key);
                }
                if !out.pointer(&key).is_some_and(Value::is_object) {
                    set(out, &key, Value::Object(Map::new()));
                }
                for sub in fields {
                    self.build_field(sub, &key, out);
                }
            }
            Kind::Section { fields, .. } => {
                for sub in fields {
                    self.build_field(sub, base, out);
                }
            }
        }
    }

    fn fail(&mut self, label: &str, key: &str, message: &str) {
        self.errors.insert(key.to_owned(), message.to_owned());
        self.problems
            .push((key.to_owned(), format!("{label}: {message}")));
    }

    /// The field that shows the value at `pointer` (relative to the value the form edits): the
    /// field of that pointer, the choice of a variant or group there, the first part of a
    /// point or matrix there, or the closest field above a deeper pointer.
    pub fn field_key(&self, pointer: &str) -> Option<String> {
        if !pointer.starts_with('/') {
            return None;
        }
        if self.values.contains_key(pointer) {
            return Some(pointer.to_owned());
        }
        let choice = format!("{pointer}#");
        if self.values.contains_key(&choice) {
            return Some(choice);
        }
        let below = format!("{pointer}/");
        if let Some(k) = self.values.keys().find(|k| k.starts_with(&below)) {
            return Some(k.clone());
        }
        self.values
            .keys()
            .filter(|k| {
                let k = k.strip_suffix('#').unwrap_or(k);
                !k.is_empty() && pointer.starts_with(&format!("{k}/"))
            })
            .max_by_key(|k| k.len())
            .cloned()
    }

    /// Marks the field at `pointer` with `note` and focuses it when it is next drawn. Returns
    /// whether the form has such a field.
    pub fn locate(&mut self, pointer: &str, note: &str) -> bool {
        let Some(key) = self.field_key(pointer) else {
            return false;
        };
        self.errors.insert(key.clone(), note.to_owned());
        self.focus = Some(key);
        true
    }

    /// Focuses `response` and scrolls to it when it is the field to focus.
    fn take_focus(&mut self, key: &str, response: &egui::Response) {
        if self.focus.as_deref() == Some(key) {
            response.request_focus();
            response.scroll_to_me(Some(egui::Align::Center));
            self.focus = None;
            self.focused = Some(key.to_owned());
        }
    }

    /// Draws the fields; `salt` keeps widget ids apart between forms. A field to focus that is
    /// not drawn (in a variant not chosen) is not focused later.
    pub fn ui(&mut self, ui: &mut Ui, salt: &str, fields: &[Field]) {
        for field in fields {
            self.field_ui(ui, salt, field, "");
        }
        self.focus = None;
    }

    /// The error of `key` as shown under its field.
    fn error_text(&self, key: &str) -> Option<String> {
        self.errors.get(key).map(|e| format!("⚠ {e}"))
    }

    /// Whether a field under `field` (at `base`) has an error: a collapsed section holding one
    /// opens.
    fn has_error(&self, field: &Field, base: &str) -> bool {
        let key = format!("{base}{}", field.ptr);
        match &field.kind {
            Kind::Section { fields, .. } => fields.iter().any(|f| self.has_error(f, base)),
            _ => {
                let (sub, choice) = (format!("{key}/"), format!("{key}#"));
                self.errors
                    .keys()
                    .any(|k| *k == key || k.starts_with(&sub) || k.starts_with(&choice))
            }
        }
    }

    fn row<'a>(field: &'a Field, label: &'a str, error: Option<&'a str>) -> FieldRow<'a> {
        let mut row = FieldRow::new(label).error(error);
        row.hint = field.hint.as_deref();
        row.tooltip = field.tooltip.as_deref();
        row
    }

    fn field_ui(&mut self, ui: &mut Ui, salt: &str, field: &Field, base: &str) {
        let key = format!("{base}{}", field.ptr);
        match &field.kind {
            Kind::Num { required } | Kind::Int { required } | Kind::Text { required } => {
                let hint = if *required { "required" } else { "default" };
                let error = self.error_text(&key);
                let row = Self::row(field, &field.label, error.as_deref()).required(*required);
                let mut s = self.values.get(&key).cloned().unwrap_or_default();
                let r = theme::field_row(ui, row, |ui, w| {
                    theme::text_edit(ui, &mut s, &field.label, hint, w)
                });
                self.take_focus(&key, &r);
                self.values.insert(key, s);
            }
            Kind::Bool => {
                let mut b = self.text(&key) == "true";
                let r = self.check_row(ui, field, &key, &mut b);
                self.take_focus(&key, &r);
                if r.changed() {
                    self.values.insert(key, b.to_string());
                }
            }
            Kind::Choice(options) => {
                let current = self.text(&key).to_owned();
                let mut chosen = current.clone();
                let shown = if current.is_empty() {
                    "default"
                } else {
                    &current
                };
                let error = self.error_text(&key);
                let row = Self::row(field, &field.label, error.as_deref());
                let options: Vec<(String, &str)> = options
                    .iter()
                    .map(|o| {
                        let text = if o.is_empty() { "default" } else { o.as_str() };
                        (o.clone(), text)
                    })
                    .collect();
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{key}");
                    combo(ui, &id, &field.label, shown, w, &options, &mut chosen)
                });
                self.take_focus(&key, &r);
                if chosen != current {
                    self.values.insert(key.clone(), chosen);
                }
            }
            Kind::IntList => {
                let error = self.error_text(&key);
                let row = Self::row(field, &field.label, error.as_deref());
                let mut s = self.values.get(&key).cloned().unwrap_or_default();
                let r = theme::field_row(ui, row, |ui, w| {
                    theme::text_edit(ui, &mut s, &field.label, "0, 1, 2", w)
                });
                self.take_focus(&key, &r);
                self.values.insert(key, s);
            }
            Kind::Nums { n, required } => {
                let hint = if *required { "required" } else { "default" };
                let names: &[&str] = if *n == 2 {
                    &["min", "max"]
                } else {
                    &["x", "y", "z", "w"]
                };
                let error = (0..*n).find_map(|i| self.error_text(&format!("{key}/{i}")));
                let row = Self::row(field, &field.label, error.as_deref()).required(*required);
                let mut texts: Vec<String> = (0..*n)
                    .map(|i| {
                        let k = format!("{key}/{i}");
                        self.values.get(&k).cloned().unwrap_or_default()
                    })
                    .collect();
                // The parts side by side, each with its axis before it; in the field column
                // when they fit there, else on a line of their own under the label.
                let parts = |ui: &mut Ui, w: f32, texts: &mut Vec<String>| {
                    let mut responses = Vec::new();
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let shown = names.len().min(*n).max(1) as f32;
                    let each = ((w - 3.0 * (shown - 1.0)) / shown - 14.0).max(24.0);
                    for (i, axis) in names.iter().take(*n).enumerate() {
                        if let Some(t) = texts.get_mut(i) {
                            let small = egui::RichText::new(*axis)
                                .size(theme::size::SMALL)
                                .color(theme::color::HINT);
                            ui.label(small);
                            let label = format!("{} {axis}", field.label);
                            responses.push(theme::text_edit(ui, t, &label, hint, each));
                        }
                    }
                    responses
                };
                let full = ui.available_width();
                let column = full - theme::label_width(full) - 60.0;
                let responses = if column / (*n).max(1) as f32 >= 50.0 {
                    theme::field_row(ui, row, |ui, w| parts(ui, w, &mut texts))
                } else {
                    let unit = row.unit;
                    let under = FieldRow { unit: None, ..row };
                    theme::field_row(ui, under, |_, _| {});
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::M);
                        let w = ui.available_width() - if unit.is_some() { 40.0 } else { 0.0 };
                        let responses = parts(ui, w, &mut texts);
                        if let Some(u) = unit {
                            theme::hint(ui, u);
                        }
                        responses
                    })
                    .inner
                };
                for (i, r) in responses.iter().enumerate() {
                    self.take_focus(&format!("{key}/{i}"), r);
                }
                for (i, t) in texts.into_iter().enumerate() {
                    self.values.insert(format!("{key}/{i}"), t);
                }
            }
            Kind::Rows { rows, cols } => {
                let (name, _) = theme::split_unit(&field.label);
                ui.label(egui::RichText::new(name).color(theme::color::LABEL));
                let gap = ui.spacing().item_spacing.x;
                let n = (*cols).max(1) as f32;
                let each = ((ui.available_width() - gap * (n - 1.0)) / n).max(30.0);
                for r in 0..*rows {
                    ui.horizontal(|ui| {
                        for c in 0..*cols {
                            let label = format!("{} row {} column {}", field.label, r + 1, c + 1);
                            let k = format!("{key}/{r}/{c}");
                            let mut s = self.values.get(&k).cloned().unwrap_or_default();
                            let r = theme::text_edit(ui, &mut s, &label, "", each);
                            self.take_focus(&k, &r);
                            self.values.insert(k, s);
                        }
                    });
                }
                for r in 0..*rows {
                    for c in 0..*cols {
                        if let Some(e) = self.error_text(&format!("{key}/{r}/{c}")) {
                            ui.colored_label(theme::color::ERROR, e);
                        }
                    }
                }
                if let Some(h) = &field.hint {
                    theme::hint(ui, h);
                }
            }
            Kind::Variant { optional, variants } => {
                let ckey = format!("{key}#");
                let current = self.text(&ckey).to_owned();
                let known = current.is_empty() || variants.iter().any(|v| v.name == current);
                let error = self.error_text(&ckey);
                let row = Self::row(field, &field.label, error.as_deref());
                if !known {
                    // A value this editor does not offer (from a file): shown, kept as it is.
                    theme::field_row(ui, row, |ui, _| {
                        ui.label(format!("{current} (not editable here)"));
                    });
                    return;
                }
                let mut chosen = current.clone();
                let shown = if current.is_empty() { "none" } else { &current };
                let mut options: Vec<(String, &str)> = Vec::new();
                if *optional {
                    options.push((String::new(), "none"));
                }
                options.extend(variants.iter().map(|v| (v.name.clone(), v.name.as_str())));
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{ckey}");
                    combo(ui, &id, &field.label, shown, w, &options, &mut chosen)
                });
                self.take_focus(&ckey, &r);
                if chosen != current {
                    self.values.insert(ckey, chosen.clone());
                }
                if let Some(var) = variants.iter().find(|v| v.name == chosen)
                    && !var.fields.is_empty()
                {
                    let vbase = format!("{key}/{}", escape(&var.name));
                    ui.indent(format!("{salt}{key}/indent"), |ui| {
                        for sub in &var.fields {
                            self.field_ui(ui, salt, sub, &vbase);
                        }
                    });
                }
            }
            Kind::Tagged { variants, .. } => {
                let ckey = format!("{key}#");
                let current = self.text(&ckey).to_owned();
                let mut chosen = current.clone();
                let error = self.error_text(&ckey);
                let row = Self::row(field, &field.label, error.as_deref());
                let options: Vec<(String, &str)> = variants
                    .iter()
                    .map(|v| (v.name.clone(), v.name.as_str()))
                    .collect();
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{ckey}");
                    combo(ui, &id, &field.label, &current, w, &options, &mut chosen)
                });
                self.take_focus(&ckey, &r);
                if chosen != current {
                    self.values.insert(ckey.clone(), chosen.clone());
                }
                if let Some(var) = variants.iter().find(|v| v.name == chosen) {
                    ui.indent(format!("{salt}{key}/indent"), |ui| {
                        for sub in &var.fields {
                            self.field_ui(ui, salt, sub, &key);
                        }
                    });
                }
            }
            Kind::Group { optional, fields } => {
                let ckey = format!("{key}#");
                let mut on = !*optional || self.text(&ckey) == "true";
                if *optional {
                    let r = self.check_row(ui, field, &ckey, &mut on);
                    self.take_focus(&ckey, &r);
                    if r.changed() {
                        self.values.insert(ckey, on.to_string());
                    }
                }
                if on {
                    ui.indent(format!("{salt}{key}/indent"), |ui| {
                        for sub in fields {
                            self.field_ui(ui, salt, sub, &key);
                        }
                    });
                }
            }
            Kind::Section {
                title,
                advanced,
                fields,
            } => {
                let open = *advanced && self.has_error(field, base);
                let draw = |ui: &mut Ui| {
                    for sub in fields {
                        self.field_ui(ui, salt, sub, base);
                    }
                };
                if *advanced {
                    theme::advanced(ui, format!("{salt}{key}/{title}"), open, draw);
                } else {
                    theme::group(ui, title, draw);
                }
            }
        }
    }

    /// A check box in the field column, its label in the label column, the error of `key`
    /// under it; returns its response.
    fn check_row(&self, ui: &mut Ui, field: &Field, key: &str, on: &mut bool) -> egui::Response {
        let error = self.error_text(key);
        let row = Self::row(field, &field.label, error.as_deref());
        theme::field_row(ui, row, |ui, _| {
            let r = ui.add(egui::Checkbox::without_text(on));
            let (label, value) = (field.label.clone(), *on);
            r.widget_info(move || {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, value, label.clone())
            });
            r
        })
    }
}

/// A choice in a field row, `width` wide, with `label` as its accessibility label; `options`
/// are (value, text shown).
fn combo(
    ui: &mut Ui,
    id: &str,
    label: &str,
    shown: &str,
    width: f32,
    options: &[(String, &str)],
    chosen: &mut String,
) -> egui::Response {
    let r = egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for (value, text) in options {
                ui.selectable_value(chosen, value.clone(), *text);
            }
        });
    let (label, shown) = (label.to_owned(), shown.to_owned());
    r.response.widget_info(move || {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label.clone());
        info.current_text_value = Some(shown.clone());
        info
    });
    r.response
}

/// A number as the user typed it: finite, in Rust's float syntax. `inf` and `NaN` parse as
/// floats but are no lengths (AGENTS.md rule 3: reject them at the boundary).
fn parse_num(s: &str) -> Result<Value, String> {
    match s.parse::<f64>() {
        Ok(x) if x.is_finite() => serde_json::Number::from_f64(x)
            .map(Value::Number)
            .ok_or_else(|| format!("not a number: {s}")),
        Ok(_) => Err(format!("not a finite number: {s}")),
        Err(_) if s.is_empty() => Err("required".to_owned()),
        Err(_) => Err(format!("not a number: {s}")),
    }
}

/// A JSON number as text: the shortest form that reads back to the same value.
pub(crate) fn number_text(v: &Value) -> String {
    match v {
        Value::Number(n) => match (n.as_u64(), n.as_i64(), n.as_f64()) {
            (Some(u), _, _) => u.to_string(),
            (_, Some(i), _) => i.to_string(),
            (_, _, Some(f)) => f.to_string(),
            _ => n.to_string(),
        },
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// One reference token of a JSON pointer (RFC 6901).
pub(crate) fn escape(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

fn tokens(ptr: &str) -> Vec<String> {
    ptr.split('/').skip(1).map(unescape).collect()
}

/// Writes `value` at `ptr`, creating missing objects on the way; an array element must exist.
fn set(root: &mut Value, ptr: &str, value: Value) {
    let toks = tokens(ptr);
    let Some((last, path)) = toks.split_last() else {
        *root = value;
        return;
    };
    let mut cur = root;
    for t in path {
        cur = match cur {
            Value::Object(m) => m
                .entry(t.clone())
                .or_insert_with(|| Value::Object(Map::new())),
            Value::Array(a) => match t.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                Some(v) => v,
                None => return,
            },
            other => {
                *other = Value::Object(Map::new());
                match other {
                    Value::Object(m) => m
                        .entry(t.clone())
                        .or_insert_with(|| Value::Object(Map::new())),
                    _ => return,
                }
            }
        };
    }
    match cur {
        Value::Object(m) => {
            m.insert(last.clone(), value);
        }
        Value::Array(a) => {
            if let Some(slot) = last.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                *slot = value;
            }
        }
        other => {
            let mut m = Map::new();
            m.insert(last.clone(), value);
            *other = Value::Object(m);
        }
    }
}

fn remove(root: &mut Value, ptr: &str) {
    let toks = tokens(ptr);
    let Some((last, path)) = toks.split_last() else {
        return;
    };
    let mut cur = root;
    for t in path {
        cur = match cur {
            Value::Object(m) => match m.get_mut(t) {
                Some(v) => v,
                None => return,
            },
            Value::Array(a) => match t.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                Some(v) => v,
                None => return,
            },
            _ => return,
        };
    }
    if let Value::Object(m) = cur {
        m.remove(last);
    }
}

/// A JSON Merge Patch (RFC 7396) that turns `old` into `new`; `None` when they are equal.
/// `new` holds no nulls (a form never writes one), so a null in the patch always means
/// "remove".
pub(crate) fn merge_diff(old: &Value, new: &Value) -> Option<Value> {
    if old == new {
        return None;
    }
    match (old, new) {
        (Value::Object(o), Value::Object(n)) => {
            let mut patch = Map::new();
            for (k, nv) in n {
                match o.get(k) {
                    Some(ov) => {
                        if let Some(p) = merge_diff(ov, nv) {
                            patch.insert(k.clone(), p);
                        }
                    }
                    None => {
                        patch.insert(k.clone(), nv.clone());
                    }
                }
            }
            for k in o.keys() {
                if !n.contains_key(k) {
                    patch.insert(k.clone(), Value::Null);
                }
            }
            Some(Value::Object(patch))
        }
        _ => Some(new.clone()),
    }
}

/// JSON Patch (RFC 6902) operations under `base` that turn `old` into `new`: objects member by
/// member, anything else replaced as a whole.
pub(crate) fn json_patch(base: &str, old: &Value, new: &Value) -> Vec<Value> {
    let mut ops = Vec::new();
    patch_into(&mut ops, base, old, new);
    ops
}

fn patch_into(ops: &mut Vec<Value>, path: &str, old: &Value, new: &Value) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(o), Value::Object(n)) => {
            for k in o.keys() {
                if !n.contains_key(k) {
                    ops.push(serde_json::json!({ "op": "remove", "path": format!("{path}/{}", escape(k)) }));
                }
            }
            for (k, nv) in n {
                let p = format!("{path}/{}", escape(k));
                match o.get(k) {
                    Some(ov) => patch_into(ops, &p, ov, nv),
                    None => ops.push(serde_json::json!({ "op": "add", "path": p, "value": nv })),
                }
            }
        }
        _ => ops.push(serde_json::json!({ "op": "replace", "path": path, "value": new })),
    }
}

#[cfg(test)]
mod tests;
