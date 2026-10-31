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
//! Click-to-locate (the Messages tab, M2b.3): [`Form::locate`] finds the field a pointer of the
//! engine names, marks it with the message and focuses it when the form is next drawn.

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
    /// The visible label; also the accessibility label of the widget.
    pub label: String,
    /// Relative JSON pointer (`/heights/bottom`).
    pub ptr: String,
    pub kind: Kind,
}

impl Field {
    pub fn new(label: &str, ptr: &str, kind: Kind) -> Self {
        Field {
            label: label.to_owned(),
            ptr: ptr.to_owned(),
            kind,
        }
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

    fn field_ui(&mut self, ui: &mut Ui, salt: &str, field: &Field, base: &str) {
        let key = format!("{base}{}", field.ptr);
        match &field.kind {
            Kind::Num { required } | Kind::Int { required } | Kind::Text { required } => {
                let hint = if *required { "required" } else { "default" };
                self.text_row(ui, &field.label, &key, hint);
            }
            Kind::Bool => {
                let mut b = self.text(&key) == "true";
                let r = ui.checkbox(&mut b, field.label.as_str());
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
                let r = egui::ComboBox::new(format!("{salt}{key}"), field.label.as_str())
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for o in options {
                            let text = if o.is_empty() { "default" } else { o.as_str() };
                            ui.selectable_value(&mut chosen, o.clone(), text);
                        }
                    });
                self.take_focus(&key, &r.response);
                if chosen != current {
                    self.values.insert(key.clone(), chosen);
                }
                self.error_ui(ui, &key);
            }
            Kind::IntList => self.text_row(ui, &field.label, &key, "0, 1, 2"),
            Kind::Nums { n, required } => {
                let hint = if *required { "required" } else { "default" };
                ui.horizontal(|ui| {
                    ui.label(field.label.as_str());
                    let names: &[&str] = if *n == 2 {
                        &["min", "max"]
                    } else {
                        &["x", "y", "z", "w"]
                    };
                    for (i, axis) in names.iter().take(*n).enumerate() {
                        let label = format!("{} {axis}", field.label);
                        let k = format!("{key}/{i}");
                        self.text_edit(ui, &label, &k, hint, 52.0);
                    }
                });
                for i in 0..*n {
                    self.error_ui(ui, &format!("{key}/{i}"));
                }
            }
            Kind::Rows { rows, cols } => {
                ui.label(field.label.as_str());
                for r in 0..*rows {
                    ui.horizontal(|ui| {
                        for c in 0..*cols {
                            let label = format!("{} row {} column {}", field.label, r + 1, c + 1);
                            let k = format!("{key}/{r}/{c}");
                            self.text_edit(ui, &label, &k, "", 48.0);
                        }
                    });
                }
                for r in 0..*rows {
                    for c in 0..*cols {
                        self.error_ui(ui, &format!("{key}/{r}/{c}"));
                    }
                }
            }
            Kind::Variant { optional, variants } => {
                let ckey = format!("{key}#");
                let current = self.text(&ckey).to_owned();
                let known = current.is_empty() || variants.iter().any(|v| v.name == current);
                if !known {
                    // A value this editor does not offer (from a file): shown, kept as it is.
                    ui.label(format!("{}: {current} (not editable here)", field.label));
                    return;
                }
                let mut chosen = current.clone();
                let shown = if current.is_empty() { "none" } else { &current };
                let r = egui::ComboBox::new(format!("{salt}{ckey}"), field.label.as_str())
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if *optional {
                            ui.selectable_value(&mut chosen, String::new(), "none");
                        }
                        for v in variants {
                            ui.selectable_value(&mut chosen, v.name.clone(), &v.name);
                        }
                    });
                self.take_focus(&ckey, &r.response);
                self.error_ui(ui, &ckey);
                if chosen != current {
                    self.values.insert(ckey, chosen.clone());
                }
                if let Some(var) = variants.iter().find(|v| v.name == chosen) {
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
                let r = egui::ComboBox::new(format!("{salt}{ckey}"), field.label.as_str())
                    .selected_text(&current)
                    .show_ui(ui, |ui| {
                        for v in variants {
                            ui.selectable_value(&mut chosen, v.name.clone(), &v.name);
                        }
                    });
                self.take_focus(&ckey, &r.response);
                if chosen != current {
                    self.values.insert(ckey.clone(), chosen.clone());
                }
                self.error_ui(ui, &ckey);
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
                    let r = ui.checkbox(&mut on, field.label.as_str());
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
        }
    }

    fn text_row(&mut self, ui: &mut Ui, label: &str, key: &str, hint: &str) {
        ui.horizontal(|ui| {
            let l = ui.label(label);
            let mut s = self.values.get(key).cloned().unwrap_or_default();
            let r = ui.add(
                egui::TextEdit::singleline(&mut s)
                    .hint_text(hint)
                    .desired_width(120.0),
            );
            let r = r.labelled_by(l.id);
            self.take_focus(key, &r);
            self.values.insert(key.to_owned(), s);
        });
        self.error_ui(ui, key);
    }

    /// A text field without a visible label (the parts of a point or matrix); `label` is its
    /// accessibility label.
    fn text_edit(&mut self, ui: &mut Ui, label: &str, key: &str, hint: &str, width: f32) {
        let mut s = self.values.get(key).cloned().unwrap_or_default();
        let r = ui.add(
            egui::TextEdit::singleline(&mut s)
                .hint_text(hint)
                .desired_width(width),
        );
        let label = label.to_owned();
        r.widget_info(move || {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label.clone())
        });
        self.take_focus(key, &r);
        self.values.insert(key.to_owned(), s);
    }

    fn error_ui(&self, ui: &mut Ui, key: &str) {
        if let Some(e) = self.errors.get(key) {
            ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {e}"));
        }
    }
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
