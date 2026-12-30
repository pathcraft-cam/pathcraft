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
//! left, the unit after the field, and the error under it. What a field means (its hint) is
//! no line under it but the first paragraph of its label's tooltip, before the longer
//! tooltip, and the field's accessibility description (M2d.3: the inspector crowded with
//! notes otherwise; the preferences can leave hints out). Under a field stays only what the
//! user must see while editing: an error, a note on its state ([`Field::note`]), where its
//! value came from, its value in a second unit, and the default too long for the field. An
//! empty optional field shows the default it stands for. A
//! [`Kind::Section`] groups fields under a title, or under a collapsed "Advanced" header; it
//! adds no level to the value, so grouping never changes what a form reads or writes.
//!
//! What a field's value means is checked by the job's validator, never here: the editors run
//! `job.validate` on the job as the edit would leave it before they send the edit, and
//! [`Form::mark`] puts each problem beside the field its pointer names (M2b.4).
//!
//! Click-to-locate (the Messages tab, M2b.3): [`Form::locate`] finds the field a pointer of the
//! engine names with the same lookup as [`Form::mark`], marks it with the message and focuses
//! it when the form is next drawn. A section adds no pointer level, so a field in one is found
//! like any other; a collapsed "Advanced" section holding a marked field opens, whether the
//! mark came from the validator or from a located message.
//!
//! Changed values are marked where they are (M2d.5): a field whose value differs from the saved
//! one ([`Form::loaded`]: the job's, or for a new item its starting template and the tool
//! preset that filled it) has a dot before its label ([`theme::changed_dot`], drawn in code, so
//! the mark is not colour alone) and a tinted fill ([`theme::color::CHANGED`]); the label's and
//! the field's tooltips add "Changed: was <saved value>" with the unit, and the field's
//! accessibility node carries the same note as its *description* (its label stays the test
//! handle, its value the value), so the tests and screen readers find a changed field by it. A
//! value changed back is no longer marked (values compare trimmed, as they are read). Every
//! field kind is marked: a point's parts and a matrix's numbers one by one (the dot and the
//! note on the row), a variant by its choice (a corner picked on the drawing counts as its
//! choice), a list by its items (one added or removed marks the list; an added item's fields
//! are new). A field of a list item compares with the item it was when loaded, so removing an
//! item marks no field of the items after it. A field with a problem shows both: the problem
//! under it in place of the hint, as before, and the dot, tint and note of the change; neither
//! hides the other. A folded "Advanced" section holding changed fields says so on its header
//! (the dot, and "Changed fields inside: Step down, Entry" as its tooltip and description), so
//! a change is never hidden; unfolded, the fields show their own marks. The editor's state as a
//! whole is said in its footer only.
//!
//! Each changed field that has a saved value has a reset arrow (M2g.5, [`theme::reset_arrow`])
//! at the end of its label column, just before the field (a list's and a matrix's after their
//! names): a click puts that field's saved value back ([`Form::reset_field`]), the whole field
//! (a point's parts, a choice with its variant's fields, a list with its items). Its
//! accessibility name is "Reset <label>" and its tooltip names the value it goes back to. It is
//! form-local and runs no command, and the field's problems go with its value. A field
//! of an added list item has no saved value and no arrow. The footer's *Reset all* does the
//! same for every field ([`crate::editors`]).

use crate::corner_picker;
use crate::corner_picker::Spot;
use crate::icons::Icon;
use crate::labels::Table;
use crate::stock_size;
use crate::stock_size::Around;
use crate::stock_size::At;
use crate::theme;
use crate::theme::FieldRow;
use crate::units;
use crate::units::Units;
use crate::view3d::scene::Bounds;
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
    /// Indices: `0, 2, 5`, kept counted from `first` (contours from 1, M2b.15) and written
    /// counted from 0. Never typed (M2d.1): the field shows a summary ("3 contours: 1, 2, 5",
    /// [`crate::labels::chosen_summary`], `one` and `many` naming an item), and the list is
    /// chosen elsewhere (an operation's contours in the 3D view, `crate::geometry_mode`). An
    /// empty list is an error: it would select nothing.
    IntList {
        first: u32,
        one: &'static str,
        many: &'static str,
    },
    /// A text value the form keeps and never shows, written at the absolute pointer `at`
    /// beside the value it belongs to (M2h.11: the part file an operation's faces were chosen
    /// in, `geometry.faces_sha256`, which `crate::geometry_mode` sets with the faces). It is a
    /// field of a [`Kind::Variant`]'s variant: its key lies under the variant's, so it is
    /// reset with the variant's field, it is written while that variant is chosen, and it is
    /// left out when another variant is (the value goes with what it describes). Empty leaves
    /// it out.
    Kept {
        at: &'static str,
    },
    /// A button in the form that asks its editor for what the form cannot do itself (M2d.1:
    /// *Select geometry*, choosing an operation's contours in the 3D view): it has no value,
    /// and a click sets [`Form::requested`] to the field's label. `why_not` says why it cannot
    /// be used now (it is then disabled, with that tooltip).
    Request {
        why_not: Option<String>,
    },
    /// Buttons on one row that ask the editor for what the form cannot do itself (M2d.9: an
    /// operation's *Load from library* and *Save to library*, `editors::library_feeds`): no
    /// value; a click sets [`Form::pressed`] to the button's accessibility name. The field's
    /// note ([`Field::note`]) is the row's; a row with no buttons and no note is not drawn.
    Buttons(Vec<FormButton>),
    /// `n` numbers in an array (a point). Not required: all empty leaves it out.
    Nums {
        n: usize,
        required: bool,
    },
    /// Columns `cols` of a `rows` × `width` matrix, identity where the value is absent. Two
    /// fields may edit different columns of one matrix (a part's move and its rotation).
    Matrix {
        rows: usize,
        width: usize,
        cols: std::ops::Range<usize>,
    },
    /// An externally tagged enum: `"name"` for a unit variant, `{"name": body}` otherwise.
    /// `absent` says what an absent value is.
    Variant {
        absent: Absent,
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
    /// An array of strings (M2n.1: a machine's kinematic chain, its spindle's directions). With
    /// `options`, a check box per option, labelled "<label>: <option>", and the array holds the
    /// checked ones in the order they were loaded and then checked; without, the array is typed
    /// as words separated by commas or spaces (`X, Y, Z`). The value is kept as those words
    /// joined by `, `. An empty array is written as one: whether it may be empty is the
    /// validator's to say.
    Strings {
        options: Vec<String>,
    },
    /// A value that is the bare word `word` or an object of `fields` (pointers relative to the
    /// object): an untagged choice of the format (M2n.1: a rotary axis's range, `"continuous"`
    /// or `{min, max}`). A switch labelled by the field stands for the word; off, the fields
    /// show. Its state is kept under the pointer with `#` appended, as a group's switch; an
    /// absent value shows the switch on.
    WordOr {
        word: String,
        fields: Vec<Field>,
    },
    /// An array of objects, each with `fields` (pointers relative to the item), added and
    /// removed with buttons; `item` names one ("preset"). No items leave the value out.
    List {
        item: String,
        fields: Vec<Field>,
    },
    /// A box `{min, max}` given by its X, Y and Z sizes and where the part sits in it (the
    /// stock by its size, M2c.3; the arithmetic is [`crate::stock_size`]'s). The sizes are
    /// kept under `size/0` to `size/2`, the placement under `at/0` to `at/2`; the corners are
    /// never shown. A problem the validator finds at the box's `min` or `max` marks the size
    /// of its axis ([`Form::field_key`]). An axis whose size and placement are as loaded
    /// keeps the value's numbers exactly.
    SizedBox {
        around: Around,
    },
    /// A cylinder `{axis, center, radius, length}` given by its diameter, length and an axis
    /// chosen from X, Y and Z of the job frame (M2h.6), its centre over the part's box's, its
    /// length along the axis. The axis is kept under `axis` (`x`, `y`, `z`, or `other` for a
    /// loaded axis along none of them, shown as it is and not edited), the diameter and length
    /// under `size/0` and `size/1`. A cylinder whose axis, diameter and length are as loaded
    /// keeps the value's numbers exactly; a new axis is the positive unit vector, an axis
    /// left as loaded keeps its own vector (−X stays −X).
    SizedCylinder {
        around: Around,
    },
    /// A box `{min, max}` given by its low corner and its sizes along X, Y and Z (a fixture,
    /// M2l.6): the corner under `at/0` to `at/2` on a row named `position` (the field's unit
    /// after it), the sizes under `size/0` to `size/2` on the field's own row. A box whose
    /// corner and sizes are as loaded keeps the value's numbers exactly; a size must be above
    /// 0. A problem the validator finds at the box's `min` or `max` marks the row of its axis.
    CornerBox {
        position: String,
    },
}

/// One button of a [`Kind::Buttons`] row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FormButton {
    /// What it shows ("Save to library").
    pub text: String,
    /// Its accessibility name, the tests' handle and what [`Form::pressed`] says
    /// ("Save feeds to library").
    pub name: String,
    pub icon: Icon,
    pub tooltip: String,
    /// Why it cannot be used now: it is then disabled, with this tooltip.
    pub why_not: Option<String>,
}

/// What a [`Kind::Variant`] whose value is absent shows and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Absent {
    /// The choice `none`, which leaves the value out (an optional value).
    Omit,
    /// The first variant: the format's default.
    First,
    /// Nothing chosen: the format has no default, so the user must choose (an error until
    /// then).
    Ask,
}

#[derive(Debug, Clone)]
pub(crate) struct Variant {
    pub name: String,
    /// The body's fields, pointers relative to the body (`""`: the body itself, a newtype).
    /// Empty: a unit variant, written as the bare name.
    pub fields: Vec<Field>,
    /// Offered only to a value loaded with it: the editor no longer makes this choice, but a
    /// file that has it shows it and keeps it until the user chooses another ([`Self::retired`]).
    pub retired: bool,
}

impl Variant {
    pub fn unit(name: &str) -> Self {
        Variant {
            name: name.to_owned(),
            fields: Vec::new(),
            retired: false,
        }
    }

    pub fn with(name: &str, fields: Vec<Field>) -> Self {
        Variant {
            name: name.to_owned(),
            fields,
            retired: false,
        }
    }

    /// This variant, offered only while the value was loaded with it.
    pub fn retired(mut self) -> Self {
        self.retired = true;
        self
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
    /// What it means, in a few words: first in its label's tooltip and its accessibility
    /// description, never a line under it (M2d.3), while the preferences show hints.
    pub hint: Option<String>,
    /// A line under the field that states something the user must see while editing (the
    /// feeds' difference from the library preset, M2d.9), always shown.
    pub note: Option<String>,
    /// More on hovering its label.
    pub tooltip: Option<String>,
    /// What an empty optional field stands for, shown in it: the format's default
    /// (`"0.4"`, `"stock top"`). Without it the field shows "default".
    pub placeholder: Option<String>,
    /// The words a choice or variant shows for each of the format's values (M2b.15); the
    /// value written stays the format's.
    pub labels: Option<&'static Table>,
    /// Words for values known only while the editor runs (an operation's Tool choice: a tool
    /// of the user's library, M2b.18); they come before `labels`. The value written stays the
    /// value.
    pub texts: Vec<(String, String)>,
    /// A drawn corner picker in place of a variant's side choices (the coordinate origin).
    pub picker: Option<CornerPicker>,
    /// The number in a second unit, shown live on the line under it (M2b.20).
    pub also: Option<Also>,
    /// An optional text left empty takes the text of the field at this pointer of the same
    /// value, built before it (a tool's description its name, M2c.1).
    pub fallback: Option<String>,
    /// A switch whose format leaves out its `false` (an option off by default, such as an
    /// operation's `rest`): left off where the value was absent, it stays absent, so an edit
    /// that does not touch it does not write it.
    pub omit_false: bool,
    /// A switch whose format takes an absent value as `true` (feed modulation of adaptive
    /// passes): it shows on where the value is absent, such as in an optional group just
    /// switched on.
    pub absent_on: bool,
    /// An optional text whose format leaves it out when there is none (a wood's or a
    /// plastic's kind, M2h.2): left empty, it is written absent, never as an empty text.
    pub omit_empty: bool,
    /// Shown, built and counted only while the optional group at this pointer (relative to
    /// the field's parent) is on: the rest of a group whose switch and first fields stand in
    /// the main section, under *Advanced* (M2l.16). While it is off the field writes nothing.
    pub while_on: Option<String>,
    /// A length that stays in the unit its label names whatever the display units are (M2n.1:
    /// a controller's arc tolerance, a setting the controller holds in mm and far finer than
    /// the inches a form shows).
    pub own_unit: bool,
    /// A number written at this pointer of the same value too, where the value had none or
    /// the number changed (a drill's cut feed, its plunge feed, M2l.7): a value loaded with
    /// its own number there keeps it until this field is edited.
    pub copy_to: Option<String>,
}

/// A number field's value shown in a second unit as well (M2b.20): a stepover as a fraction of
/// the tool diameter also in mm, and one in mm also as a fraction, `0.4 × Ø = 2.4 mm`. The
/// value written stays the field's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Also {
    /// The second value is the field's times this (the tool diameter, or its inverse).
    pub factor: f64,
    /// The second value's unit (one of [`theme::UNITS`]).
    pub unit: &'static str,
}

impl Also {
    /// `0.4 × Ø = 2.4 mm` for `text` in a field of unit `own`; nothing when `text` is no
    /// finite number.
    pub fn text(&self, text: &str, own: &str) -> Option<String> {
        let v = text.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        let other = v * self.factor;
        // Rounded as their units show a number: four decimals in inches (M2c.5).
        let shown = |x: f64, unit: &str| match units::to_mm_factor(Some(unit)) {
            Some(k) if k != 1.0 => units::trimmed(x, units::INCH_DECIMALS),
            _ => crate::status_bar::mm(x),
        };
        other.is_finite().then(|| {
            format!(
                "{} {own} = {} {}",
                shown(v, own),
                shown(other, self.unit),
                self.unit
            )
        })
    }
}

/// A [`Kind::Variant`] whose `corner` variant has the body `{x, y, z}` of a box corner (`x`
/// and `y` `min` or `max`, `z` `top` or `bottom`) is picked on a drawing of the box instead of
/// three choices; with `top_center`, the unit variant of the middle of the top too
/// ([`crate::corner_picker`]). The values written are the same.
#[derive(Debug, Clone)]
pub(crate) struct CornerPicker {
    pub corner: String,
    pub top_center: Option<String>,
}

impl Field {
    pub fn new(label: &str, ptr: &str, kind: Kind) -> Self {
        Field {
            label: label.to_owned(),
            ptr: ptr.to_owned(),
            kind,
            hint: None,
            note: None,
            tooltip: None,
            placeholder: None,
            labels: None,
            texts: Vec::new(),
            picker: None,
            also: None,
            fallback: None,
            omit_false: false,
            absent_on: false,
            omit_empty: false,
            while_on: None,
            own_unit: false,
            copy_to: None,
        }
    }

    /// Shown and built only while the optional group at `ptr` is on ([`Field::while_on`]).
    pub fn while_on(mut self, ptr: &str) -> Self {
        self.while_on = Some(ptr.to_owned());
        self
    }

    /// A length kept in its label's unit in every display unit ([`Field::own_unit`]).
    pub fn own_unit(mut self) -> Self {
        self.own_unit = true;
        self
    }

    /// A number also written at `ptr` ([`Field::copy_to`]).
    pub fn copy_to(mut self, ptr: &str) -> Self {
        self.copy_to = Some(ptr.to_owned());
        self
    }

    /// An optional text the format leaves out when empty ([`Field::omit_empty`]).
    pub fn omit_empty(mut self) -> Self {
        self.omit_empty = true;
        self
    }

    /// A switch that is on where its value is absent ([`Field::absent_on`]).
    pub fn absent_on(mut self) -> Self {
        self.absent_on = true;
        self
    }

    /// A switch whose `false` the format leaves out ([`Field::omit_false`]).
    pub fn omit_false(mut self) -> Self {
        self.omit_false = true;
        self
    }

    /// Left empty, with the text of the field at `ptr` ([`Field::fallback`]).
    pub fn or_text_of(mut self, ptr: &str) -> Self {
        self.fallback = Some(ptr.to_owned());
        self
    }

    /// With its value shown in a second unit too ([`Also`]).
    pub fn also(mut self, factor: f64, unit: &'static str) -> Self {
        self.also = Some(Also { factor, unit });
        self
    }

    /// With words for the format's values of a choice or variant.
    pub fn labels(mut self, table: &'static Table) -> Self {
        self.labels = Some(table);
        self
    }

    /// With words for values known only while the editor runs ([`Field::texts`]).
    pub fn texts(mut self, texts: Vec<(String, String)>) -> Self {
        self.texts = texts;
        self
    }

    /// A variant picked on a drawing of the box ([`CornerPicker`]).
    pub fn corner_picker(mut self, corner: &str, top_center: Option<&str>) -> Self {
        self.picker = Some(CornerPicker {
            corner: corner.to_owned(),
            top_center: top_center.map(str::to_owned),
        });
        self
    }

    /// The words shown for value `v` of this field.
    fn words<'a>(&'a self, v: &'a str) -> &'a str {
        if let Some((_, t)) = self.texts.iter().find(|(k, _)| k == v) {
            return t;
        }
        match self.labels {
            Some(t) => t.text(v),
            None => v,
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
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn advanced(fields: Vec<Field>) -> Self {
        Field::advanced_for("Advanced", fields)
    }

    /// Fields under a collapsed "Advanced" header whose accessibility label is `label`
    /// ("Advanced operation fields"), so that the headers of editors shown side by side have
    /// names of their own.
    pub fn advanced_for(label: &str, fields: Vec<Field>) -> Self {
        Field::new(
            label,
            "",
            Kind::Section {
                title: "Advanced".to_owned(),
                advanced: true,
                fields,
            },
        )
    }

    /// With what it means ([`Field::hint`]): in its label's tooltip.
    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.to_owned());
        self
    }

    /// With a line under it that states something the user must see ([`Field::note`]).
    pub fn note(mut self, note: &str) -> Self {
        self.note = Some(note.to_owned());
        self
    }

    /// The tooltip of a label drawn without a [`FieldRow`] (a list's, a matrix's): its hint,
    /// then its tooltip, else its name.
    fn block_tip(&self, name: &str) -> String {
        let parts: Vec<&str> = [self.hint.as_deref(), self.tooltip.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        if parts.is_empty() {
            name.to_owned()
        } else {
            parts.join("\n\n")
        }
    }

    /// With a tooltip on its label.
    pub fn tooltip(mut self, tooltip: &str) -> Self {
        self.tooltip = Some(tooltip.to_owned());
        self
    }

    /// With what an empty optional field stands for, shown in it.
    pub fn default_text(mut self, text: &str) -> Self {
        self.placeholder = Some(text.to_owned());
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
    /// The fields among `problems` that are empty and need a value or a choice: field key →
    /// label.
    pub missing: BTreeMap<String, String>,
    /// Where a field's value came from, shown under it while the value is unchanged (a feed
    /// from the tool's preset for the stock's material): field key → (value, source).
    pub sources: BTreeMap<String, (String, String)>,
    /// What `sources` were taken for (a new operation's tool), so the editor can take them
    /// again when it changes.
    pub sources_for: Option<String>,
    /// The field to focus and scroll to when it is next drawn ([`Form::locate`]).
    pub focus: Option<String>,
    /// The field focused last (for tests and `ui.state`).
    pub focused: Option<String>,
    /// The key of the value field (a number, a text, a switch, a choice) whose row is under
    /// the pointer, else of the one that holds the keyboard focus, as of the last
    /// [`Form::ui`]: what a picture beside the form highlights (the tool drawing's dimension,
    /// M2i.4).
    pub hover: Option<String>,
    /// The key of the value field whose row [`Form::ui`] highlights: the one a picture beside
    /// the form points at.
    pub lit: Option<String>,
    /// The field that holds the keyboard focus, while [`Form::ui`] draws.
    held: Option<String>,
    /// The values as loaded (and as a new operation's preset filled them): a form whose values
    /// differ has unsaved changes ([`Form::changed`], M2b.20).
    pub loaded: BTreeMap<String, String>,
    /// The values when they were last checked on leaving a field ([`Form::left`]), so that a
    /// check runs at most once per change.
    pub checked: BTreeMap<String, String>,
    /// Whether the user left a field this frame: a text field lost its focus, or a choice or a
    /// switch changed. The editor then checks the values ([`crate::Shell::form_ui_with`]).
    pub left: bool,
    /// How many problems the last check on leaving a field found outside the fields of the
    /// form (another part of the job): *Apply* lists them.
    pub elsewhere: usize,
    /// `focus` only scrolls to its field, without marking or focusing it ([`Form::reveal`]).
    pub reveal: bool,
    /// The keys of the form's [`Kind::SizedBox`] fields, for [`Form::field_key`].
    pub sized: Vec<String>,
    /// The keys of the form's [`Kind::SizedCylinder`] fields, for [`Form::field_key`].
    pub cylinders: Vec<String>,
    /// The label of the [`Kind::Request`] button clicked this frame, for the editor to act on
    /// (it takes it).
    pub requested: Option<String>,
    /// The accessibility name of the [`Kind::Buttons`] button clicked this frame, for the
    /// editor to act on (it takes it).
    pub pressed: Option<String>,
    /// The units the form shows lengths in, as it was loaded (M2c.5, [`crate::units`]): its
    /// fields are drawn and read as these units name them.
    pub units: Units,
    /// The fields shown in other units than the value's (inches of a value in mm): field key →
    /// how many of the value's units one shown unit is (25.4).
    pub scaled: BTreeMap<String, f64>,
    /// The exact value of a [`Form::scaled`] field and the rounded text it was shown with
    /// (loaded, or filled in by the editor): while the field holds that text, the form writes
    /// that value, so a value shown rounded and left alone is sent unchanged.
    pub exact: BTreeMap<String, (String, Value)>,
}

impl Form {
    /// The form over `source`, lengths shown in mm.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn load(fields: &[Field], source: &Value) -> Form {
        Form::load_in(fields, source, Units::Mm)
    }

    /// The form over `source`, lengths shown and typed in `units` (M2c.5). `fields` are as
    /// [`crate::editors`] builds them, in mm: the form shows them in its units
    /// ([`crate::units::localise`]), as every method that takes fields does.
    pub fn load_in(fields: &[Field], source: &Value, units: Units) -> Form {
        let fields = &units::localise(fields, units);
        let mut f = Form {
            source: source.clone(),
            units,
            ..Form::default()
        };
        for field in fields {
            f.load_field(field, "", source);
        }
        f.loaded = f.values.clone();
        f.checked = f.values.clone();
        f
    }

    /// Whether the values differ from those loaded: the editor has unsaved changes. Spaces
    /// around a value do not count, as they do not when it is read.
    pub fn changed(&self) -> bool {
        self.values.len() != self.loaded.len()
            || self
                .values
                .iter()
                .any(|(k, v)| self.loaded.get(k).is_none_or(|l| l.trim() != v.trim()))
    }

    /// Every field back to its saved value (M2g.5, the editor's *Reset all*): the values as
    /// loaded (and as a new item's preset filled them), with no problems left beside them.
    pub fn reset_all(&mut self) {
        self.values = self.loaded.clone();
        self.checked = self.values.clone();
        self.errors.clear();
        self.problems.clear();
        self.missing.clear();
        self.elsewhere = 0;
        self.focus = None;
    }

    /// Whether the user changed field `key`: its value differs from the one loaded, or it is a
    /// new one (an added list item's) that is no longer empty.
    pub fn touched(&self, key: &str) -> bool {
        let now = self.text(key);
        match self.loaded.get(key) {
            Some(l) => l.trim() != now,
            None => !now.is_empty(),
        }
    }

    /// Takes `value` for field `key` as if it had been loaded (a preset's default filled in):
    /// it is no unsaved change.
    pub fn set_loaded(&mut self, key: &str, value: String) {
        self.loaded.insert(key.to_owned(), value.clone());
        self.checked.insert(key.to_owned(), value.clone());
        self.values.insert(key.to_owned(), value);
    }

    /// The key field `key` had when the form was loaded: a list item's fields at the index the
    /// item had then (its `{item}#`), as items move up when one before them is removed. `None`
    /// for a field of an item added since.
    fn saved_key(&self, key: &str) -> Option<String> {
        let (mut now, mut then) = (String::new(), String::new());
        for (i, t) in key.split('/').enumerate() {
            if i > 0 {
                now.push('/');
                then.push('/');
            }
            now.push_str(t);
            let item = (i > 0 && t.parse::<usize>().is_ok())
                .then(|| self.values.get(&format!("{now}#")))
                .flatten();
            match item {
                Some(was) => then.push_str(&was.trim().parse::<usize>().ok()?.to_string()),
                None => then.push_str(t),
            }
        }
        Some(then)
    }

    /// The text field `key` was saved with (trimmed); `None` for a field that was not there.
    fn saved(&self, key: &str) -> Option<&str> {
        let k = self.saved_key(key)?;
        self.loaded.get(&k).map(|s| s.trim())
    }

    /// Whether field `key`'s value differs from the saved one (M2d.5): the field is marked
    /// as changed. A field that was not there (an added list item's) differs.
    pub fn differs(&self, key: &str) -> bool {
        self.saved(key) != Some(self.text(key))
    }

    /// The note of changed field `key` ("Changed: was 2 mm"), the saved text said by `words`;
    /// `None` while the field holds its saved value.
    fn note(&self, key: &str, words: impl FnOnce(&str) -> String) -> Option<String> {
        if !self.differs(key) {
            return None;
        }
        Some(match self.saved(key) {
            Some(was) => format!("{CHANGED}: was {}", words(was)),
            None => NEW_NOTE.to_owned(),
        })
    }

    /// The note of a field of several parts (a point, a matrix column, a stock size) while any
    /// part is changed: every part's saved value, "Changed: was x 1, y 2, z 0 mm".
    fn parts_note(&self, names: &[&str], keys: &[String], unit: Option<&str>) -> Option<String> {
        if !keys.iter().any(|k| self.differs(k)) {
            return None;
        }
        if keys.iter().all(|k| self.saved(k).is_none()) {
            return Some(NEW_NOTE.to_owned());
        }
        let parts: Vec<String> = names
            .iter()
            .zip(keys)
            .map(|(n, k)| {
                let was = self.saved(k).filter(|s| !s.is_empty()).unwrap_or("empty");
                format!("{n} {was}")
            })
            .collect();
        Some(format!(
            "{CHANGED}: was {}",
            with_unit(&parts.join(", "), unit)
        ))
    }

    /// The note of list `key` while its items are not those loaded, in their order (one added
    /// or removed): "Changed: was 2 presets".
    fn list_note(&self, key: &str, item: &str) -> Option<String> {
        let count = format!("{key}#");
        let Some(was) = self.saved(&count) else {
            return Some(NEW_NOTE.to_owned());
        };
        let was: usize = was.parse().unwrap_or(0);
        let n = self.count(key);
        let same = n == was && (0..n).all(|i| self.text(&format!("{key}/{i}#")) == i.to_string());
        if same {
            return None;
        }
        Some(match was {
            0 => format!("{CHANGED}: was no {item}s"),
            1 => format!("{CHANGED}: was 1 {item}"),
            n => format!("{CHANGED}: was {n} {item}s"),
        })
    }

    /// The note of variant `key` while its choice is changed or, with a corner picker, while
    /// another corner is picked on the drawing (the corner's side choices).
    fn variant_note(
        &self,
        field: &Field,
        key: &str,
        absent: &Absent,
        variants: &[Variant],
        none: &str,
    ) -> Option<String> {
        let ckey = format!("{key}#");
        let corner = field
            .picker
            .as_ref()
            .map(|p| p.corner.as_str())
            .filter(|c| variants.iter().any(|v| v.name == *c));
        let sides = |c: &str| ["x", "y", "z"].map(|a| format!("{key}/{}/{a}", escape(c)));
        let words = |was: &str| -> String {
            if let Some(c) = corner.filter(|c| *c == was) {
                let [x, y, z] = sides(c).map(|k| self.saved(&k).unwrap_or_default().to_owned());
                if let Some(Spot::Corner { x, y, z }) = Spot::corner(&x, &y, &z) {
                    return format!("the {}", crate::labels::corner(x, y, z));
                }
            }
            match (was.is_empty(), absent) {
                (false, _) => field.words(was).to_owned(),
                (true, Absent::Ask) => "not chosen".to_owned(),
                (true, _) => none.to_owned(),
            }
        };
        if self.differs(&ckey) {
            return self.note(&ckey, words);
        }
        // The same choice, the corner: another one picked on the drawing.
        let c = corner.filter(|c| self.text(&ckey) == *c)?;
        if !sides(c).iter().any(|k| self.differs(k)) {
            return None;
        }
        let was = self.saved(&ckey)?;
        Some(format!("{CHANGED}: was {}", words(was)))
    }

    /// The labels of the changed fields among `fields` (at `base`) as they are drawn: in the
    /// chosen variant, an optional group switched on, every list item (M2d.5: a folded section
    /// names them on its header). Each label once, in form order.
    /// Whether `field` stands off because the group it follows is off ([`Field::while_on`]).
    fn off(&self, field: &Field, base: &str) -> bool {
        field
            .while_on
            .as_ref()
            .is_some_and(|p| self.text(&format!("{base}{p}#")) != "true")
    }

    fn changed_labels(&self, fields: &[Field], base: &str, out: &mut Vec<String>) {
        for field in fields {
            if self.off(field, base) {
                continue;
            }
            let key = format!("{base}{}", field.ptr);
            let ckey = format!("{key}#");
            let mut add = |changed: bool| {
                if changed && !out.contains(&field.label) {
                    out.push(field.label.clone());
                }
            };
            match &field.kind {
                Kind::Num { .. }
                | Kind::Int { .. }
                | Kind::Text { .. }
                | Kind::Bool
                | Kind::Choice(_)
                | Kind::Strings { .. }
                | Kind::IntList { .. } => add(self.differs(&key)),
                // A button, no value of its own (M2d.1); a kept value is not shown, and
                // changes only with the field it belongs to.
                Kind::Request { .. } | Kind::Buttons(_) | Kind::Kept { .. } => {}
                Kind::Nums { n, .. } => add((0..*n).any(|i| self.differs(&format!("{key}/{i}")))),
                Kind::Matrix { rows, cols, .. } => add((0..*rows).any(|r| {
                    cols.clone()
                        .any(|c| self.differs(&format!("{key}/{r}/{c}")))
                })),
                Kind::SizedBox { .. } => add((0..3).any(|i| {
                    self.differs(&format!("{key}/size/{i}"))
                        || self.differs(&format!("{key}/at/{i}"))
                })),
                Kind::SizedCylinder { .. } => {
                    add(cylinder_keys(&key).iter().any(|k| self.differs(k)))
                }
                Kind::CornerBox { .. } => {
                    add(corner_box_keys(&key).iter().any(|k| self.differs(k)))
                }
                Kind::Variant { absent, variants } => {
                    let none = field.placeholder.as_deref().unwrap_or("none");
                    add(self
                        .variant_note(field, &key, absent, variants, none)
                        .is_some());
                    let chosen = self.text(&ckey);
                    if let Some(var) = variants.iter().find(|v| v.name == chosen) {
                        let vbase = format!("{key}/{}", escape(&var.name));
                        self.changed_labels(&var.fields, &vbase, out);
                    }
                }
                Kind::Tagged { variants, .. } => {
                    add(self.differs(&ckey));
                    let chosen = self.text(&ckey);
                    if let Some(var) = variants.iter().find(|v| v.name == chosen) {
                        self.changed_labels(&var.fields, &key, out);
                    }
                }
                Kind::Group { optional, fields } => {
                    if *optional {
                        add(self.differs(&ckey));
                    }
                    if !*optional || self.text(&ckey) == "true" {
                        self.changed_labels(fields, &key, out);
                    }
                }
                Kind::WordOr { fields, .. } => {
                    add(self.differs(&ckey));
                    if self.text(&ckey) != "true" {
                        self.changed_labels(fields, &key, out);
                    }
                }
                Kind::Section { fields, .. } => self.changed_labels(fields, base, out),
                Kind::List { item, fields } => {
                    add(self.list_note(&key, item).is_some());
                    for i in 0..self.count(&key) {
                        self.changed_labels(fields, &format!("{key}/{i}"), out);
                    }
                }
            }
        }
    }

    fn load_field(&mut self, field: &Field, base: &str, root: &Value) {
        let key = format!("{base}{}", field.ptr);
        let v = root.pointer(&key);
        match &field.kind {
            Kind::Num { .. } => self.load_num(key, v, scale(field)),
            Kind::Int { .. } => {
                self.values
                    .insert(key, v.map(number_text).unwrap_or_default());
            }
            Kind::Text { .. } | Kind::Choice(_) => {
                let s = v.and_then(Value::as_str).unwrap_or_default().to_owned();
                self.values.insert(key, s);
            }
            Kind::Bool => {
                let b = v.and_then(Value::as_bool).unwrap_or(field.absent_on);
                self.values.insert(key, b.to_string());
            }
            // A button has no value.
            Kind::Request { .. } | Kind::Buttons(_) => {}
            Kind::Kept { at } => {
                let s = root.pointer(at).and_then(Value::as_str).unwrap_or_default();
                self.values.insert(key, s.to_owned());
            }
            Kind::IntList { first, .. } => {
                let shown = |n: &Value| match n.as_u64() {
                    Some(i) => i.saturating_add(u64::from(*first)).to_string(),
                    None => number_text(n),
                };
                let s = v
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(shown).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                self.values.insert(key, s);
            }
            Kind::Nums { n, .. } => {
                for i in 0..*n {
                    self.load_num(format!("{key}/{i}"), v.and_then(|a| a.get(i)), scale(field));
                }
            }
            Kind::Matrix { rows, cols, .. } => {
                for r in 0..*rows {
                    for c in cols.clone() {
                        let k = format!("{key}/{r}/{c}");
                        match v {
                            Some(m) => {
                                let x = m.get(r).and_then(|row| row.get(c));
                                self.load_num(k, x, scale(field));
                            }
                            None => {
                                if let Some(f) = scale(field) {
                                    self.scaled.insert(k.clone(), f);
                                }
                                let s = if r == c { "1" } else { "0" };
                                self.values.insert(k, s.to_owned());
                            }
                        }
                    }
                }
            }
            Kind::Variant { absent, variants } => {
                let chosen = match (v, absent) {
                    (Some(Value::String(s)), _) => s.clone(),
                    (Some(Value::Object(m)), _) => m.keys().next().cloned().unwrap_or_default(),
                    (_, Absent::First) => {
                        variants.first().map(|v| v.name.clone()).unwrap_or_default()
                    }
                    (_, Absent::Omit | Absent::Ask) => String::new(),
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
            Kind::Strings { .. } => {
                let s = v
                    .and_then(Value::as_array)
                    .map(|a| {
                        let words: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                        words.join(", ")
                    })
                    .unwrap_or_default();
                self.values.insert(key, s);
            }
            Kind::WordOr { fields, .. } => {
                let word = !v.is_some_and(Value::is_object);
                self.values.insert(format!("{key}#"), word.to_string());
                for sub in fields {
                    self.load_field(sub, &key, root);
                }
            }
            Kind::Section { fields, .. } => {
                for sub in fields {
                    self.load_field(sub, base, root);
                }
            }
            Kind::SizedBox { around } => {
                let corners = stock_size::corners(v);
                for i in 0..3 {
                    let k = format!("{key}/size/{i}");
                    let size = corners.map(|(lo, hi)| stock_size::size_text(hi[i] - lo[i]));
                    match scale(field) {
                        // The size as the mm field shows it, its value as that text reads.
                        Some(f) => {
                            let value = size.as_deref().and_then(|t| parse_num(t).ok());
                            self.load_num(k, value.as_ref(), Some(f));
                        }
                        None => {
                            self.values.insert(k, size.unwrap_or_default());
                        }
                    }
                    let at = match (corners, around) {
                        (None, _) => stock_size::DEFAULT[i].name(),
                        (Some((lo, hi)), Around::Part(b)) => {
                            stock_size::placement_of((lo[i], hi[i]), (b.min[i], b.max[i]), i).name()
                        }
                        (Some(_), Around::NoPart) => At::Custom.name(),
                        // Worked out once the part's box is known ([`Form::settle`]).
                        (Some(_), Around::Unknown(_)) => "",
                    };
                    self.values.insert(format!("{key}/at/{i}"), at.to_owned());
                }
                self.sized.push(key);
            }
            Kind::SizedCylinder { .. } => {
                let axis = match v.and_then(|c| c.get("axis")) {
                    None => "x",
                    Some(a) => cylinder_axis(a).unwrap_or("other"),
                };
                self.values.insert(format!("{key}/axis"), axis.to_owned());
                let d = v
                    .and_then(|c| c.get("radius"))
                    .and_then(Value::as_f64)
                    .map(|r| number(2.0 * r));
                let len = v.and_then(|c| c.get("length")).cloned();
                self.load_num(format!("{key}/size/0"), d.as_ref(), scale(field));
                self.load_num(format!("{key}/size/1"), len.as_ref(), scale(field));
                self.cylinders.push(key);
            }
            Kind::CornerBox { .. } => {
                let corners = stock_size::corners(v);
                for i in 0..3 {
                    let lo = corners.map(|(lo, _)| number(lo[i]));
                    // The size on the stock's grid, as it reads back.
                    let size = corners
                        .map(|(lo, hi)| units::trimmed(hi[i] - lo[i], stock_size::GRID_DECIMALS))
                        .and_then(|t| parse_num(&t).ok());
                    self.load_num(format!("{key}/at/{i}"), lo.as_ref(), scale(field));
                    self.load_num(format!("{key}/size/{i}"), size.as_ref(), scale(field));
                }
            }
            Kind::List { fields, .. } => {
                let n = v.and_then(Value::as_array).map_or(0, Vec::len);
                self.values.insert(format!("{key}#"), n.to_string());
                for i in 0..n {
                    let item = format!("{key}/{i}");
                    // Which item of the value it was, so that what the form does not show of
                    // it stays with it when an item before it is removed.
                    self.values.insert(format!("{item}#"), i.to_string());
                    for sub in fields {
                        self.load_field(sub, &item, root);
                    }
                }
            }
        }
    }

    /// Loads number field `key` with value `v`; with `scale` (M2c.5) shown in the form's
    /// units, rounded ([`crate::units`]), its exact value kept with the text shown.
    fn load_num(&mut self, key: String, v: Option<&Value>, scale: Option<f64>) {
        let Some(f) = scale else {
            self.values
                .insert(key, v.map(number_text).unwrap_or_default());
            return;
        };
        self.scaled.insert(key.clone(), f);
        let text = match v {
            Some(x @ Value::Number(n)) => match n.as_f64() {
                Some(mm) => {
                    let shown = units::trimmed(mm / f, units::INCH_DECIMALS);
                    self.exact.insert(key.clone(), (shown.clone(), x.clone()));
                    shown
                }
                None => number_text(x),
            },
            Some(x) => number_text(x),
            None => String::new(),
        };
        self.values.insert(key, text);
    }

    /// Number field `key`'s `text` as the value it writes: the exact value while the text is
    /// the one it was shown with; else the number typed, in the value's units with `scale`
    /// (× 25.4, unrounded, M2c.5).
    fn read_num(&self, key: &str, text: &str, scale: Option<f64>) -> Result<Value, String> {
        let Some(f) = scale else {
            return parse_num(text);
        };
        if self.units == Units::Mm {
            // Never the case: the fields are shown in the form's own units.
            return Err(format!(
                "shown in other units than the form's ({}); Cancel and edit it again",
                self.units.length()
            ));
        }
        if let Some((shown, v)) = self.exact.get(key)
            && shown.trim() == text
        {
            return Ok(v.clone());
        }
        let typed = parse_num(text)?;
        typed
            .as_f64()
            .map(|x| x * f)
            .filter(|x| x.is_finite())
            .map(number)
            .ok_or_else(|| format!("too large a number: {text}"))
    }

    /// The text field `key` shows for `mm_text`, a value in the value's units as the editor
    /// gives it (a preset's feed): itself, or in the form's units for a field shown in others
    /// (M2c.5); `None` when it is no finite number there.
    pub fn shown_of(&self, key: &str, mm_text: &str) -> Option<String> {
        match self.scaled.get(key) {
            None => Some(mm_text.to_owned()),
            Some(f) => {
                let x = mm_text
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())?;
                Some(units::trimmed(x / f, units::INCH_DECIMALS))
            }
        }
    }

    /// Puts `mm_text` (in the value's units) into field `key` as the editor gives it, shown in
    /// the form's units; while the field keeps the text shown, the form writes `mm_text`'s value
    /// exactly. Returns the text shown.
    pub fn set_mm(&mut self, key: &str, mm_text: &str) -> String {
        let shown = self
            .shown_of(key, mm_text)
            .unwrap_or_else(|| mm_text.to_owned());
        if self.scaled.contains_key(key) {
            match parse_num(mm_text.trim()) {
                Ok(v) => {
                    self.exact.insert(key.to_owned(), (shown.clone(), v));
                }
                Err(_) => {
                    self.exact.remove(key);
                }
            }
        }
        self.values.insert(key.to_owned(), shown.clone());
        shown
    }

    /// [`Form::set_mm`] as if it had been loaded ([`Form::set_loaded`]).
    pub fn set_loaded_mm(&mut self, key: &str, mm_text: &str) {
        let shown = self.set_mm(key, mm_text);
        self.set_loaded(key, shown);
    }

    /// The values in the value's units (mm): a field shown in other units as the value it
    /// writes ([`Form::read_num`]), the others as they are; a field that does not read stays
    /// as typed.
    pub fn mm_values(&self) -> BTreeMap<String, String> {
        let mut out = self.values.clone();
        for (k, f) in &self.scaled {
            let text = self.text(k);
            if let Ok(v) = self.read_num(k, text, Some(*f))
                && !text.is_empty()
            {
                out.insert(k.clone(), number_text(&v));
            }
        }
        out
    }

    /// The number of items of list `key`.
    pub(crate) fn count(&self, key: &str) -> usize {
        self.text(&format!("{key}#")).parse().unwrap_or(0)
    }

    /// Appends an item with empty fields to list `key`.
    pub(crate) fn add_item(&mut self, key: &str, fields: &[Field]) {
        let n = self.count(key);
        let item = format!("{key}/{n}");
        self.values.insert(format!("{item}#"), String::new());
        for sub in fields {
            self.load_field(sub, &item, &Value::Null);
        }
        self.values
            .insert(format!("{key}#"), n.saturating_add(1).to_string());
    }

    /// Removes item `i` of list `key`; the items after it move up.
    pub(crate) fn remove_item(&mut self, key: &str, i: usize) {
        let n = self.count(key);
        if i >= n {
            return;
        }
        fn shift<T>(m: &mut BTreeMap<String, T>, key: &str, i: usize) {
            let mut moved = BTreeMap::new();
            for (k, v) in std::mem::take(m) {
                let rest = k
                    .strip_prefix(key)
                    .and_then(|r| r.strip_prefix('/'))
                    .and_then(|r| {
                        let (idx, tail) = r.split_at(r.find(['/', '#']).unwrap_or(r.len()));
                        idx.parse::<usize>().ok().map(|j| (j, tail.to_owned()))
                    });
                match rest {
                    Some((j, _)) if j == i => {}
                    Some((j, tail)) if j > i => {
                        moved.insert(format!("{key}/{}{tail}", j - 1), v);
                    }
                    _ => {
                        moved.insert(k, v);
                    }
                }
            }
            *m = moved;
        }
        shift(&mut self.values, key, i);
        shift(&mut self.errors, key, i);
        shift(&mut self.scaled, key, i);
        shift(&mut self.exact, key, i);
        self.values.insert(format!("{key}#"), (n - 1).to_string());
    }

    /// The edited value: the source with every field written in. `None` when a field does not
    /// read as its type; the problems are then in `errors`.
    pub fn build(&mut self, fields: &[Field]) -> Option<Value> {
        let out = self.build_all(fields);
        self.errors.is_empty().then_some(out)
    }

    /// The edited value with every field that reads written in, and the problems of those that
    /// do not in `errors` (their values stay as in the source).
    pub fn build_all(&mut self, fields: &[Field]) -> Value {
        let fields = &units::localise(fields, self.units);
        self.errors.clear();
        self.problems.clear();
        self.missing.clear();
        let mut out = self.source.clone();
        for field in fields {
            self.build_field(field, "", &mut out);
        }
        out
    }

    fn text(&self, key: &str) -> &str {
        self.values.get(key).map(|s| s.trim()).unwrap_or_default()
    }

    fn build_field(&mut self, field: &Field, base: &str, out: &mut Value) {
        if self.off(field, base) {
            return;
        }
        let key = format!("{base}{}", field.ptr);
        let s = self.text(&key).to_owned();
        match &field.kind {
            Kind::Num { required } => match (s.is_empty(), required) {
                (true, true) => self.fail(&field.label, &key, "required"),
                (true, false) => remove(out, &key),
                (false, _) => match self.read_num(&key, &s, scale(field)) {
                    Ok(n) => {
                        if let Some(to) = &field.copy_to {
                            let to = format!("{base}{to}");
                            let source = &self.source;
                            let was = source.pointer(&key).and_then(Value::as_f64);
                            if source.pointer(&to).is_none() || was != n.as_f64() {
                                set(out, &to, n.clone());
                            }
                        }
                        set(out, &key, n)
                    }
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
                (true, false) if field.omit_empty => remove(out, &key),
                (true, false) => {
                    let other = field
                        .fallback
                        .as_ref()
                        .and_then(|f| out.pointer(&format!("{base}{f}")))
                        .and_then(Value::as_str)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned);
                    if let Some(t) = other {
                        set(out, &key, Value::String(t));
                    } else if out.pointer(&key).is_some() {
                        set(out, &key, Value::String(String::new()));
                    }
                }
                (false, _) => set(out, &key, Value::String(s)),
            },
            Kind::Bool => {
                let on = s == "true";
                if on || !field.omit_false || out.pointer(&key).is_some() {
                    set(out, &key, Value::Bool(on));
                }
            }
            Kind::Choice(options) => {
                if s.is_empty() && options.iter().any(String::is_empty) {
                    remove(out, &key);
                } else if options.contains(&s) {
                    set(out, &key, Value::String(s));
                } else {
                    self.fail(&field.label, &key, "choose one");
                }
            }
            Kind::Request { .. } | Kind::Buttons(_) => {}
            Kind::Kept { at } if s.is_empty() => remove(out, at),
            Kind::Kept { at } => set(out, at, Value::String(s)),
            Kind::IntList { .. } if s.is_empty() => {
                self.fail(
                    &field.label,
                    &key,
                    "none chosen: choose them in the 3D view",
                );
            }
            Kind::IntList { first, .. } => {
                let mut list = Vec::new();
                for part in s.split([',', ' ']).filter(|p| !p.is_empty()) {
                    match part.parse::<u32>().ok().and_then(|n| n.checked_sub(*first)) {
                        Some(n) => list.push(Value::from(n)),
                        None => {
                            return self.fail(
                                &field.label,
                                &key,
                                &format!("not a whole number ≥ {first}: {part}"),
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
                    match self.read_num(&format!("{key}/{i}"), t, scale(field)) {
                        Ok(v) => nums.push(v),
                        Err(e) => self.fail(&field.label, &format!("{key}/{i}"), &e),
                    }
                }
                if nums.len() == *n {
                    set(out, &key, Value::Array(nums));
                }
            }
            Kind::Matrix { rows, width, cols } => {
                // The matrix as the fields before this one left it, the identity where absent.
                let mut m: Vec<Vec<Value>> = (0..*rows)
                    .map(|r| {
                        (0..*width)
                            .map(|c| {
                                out.pointer(&format!("{key}/{r}/{c}"))
                                    .cloned()
                                    .unwrap_or_else(|| Value::from(u8::from(r == c)))
                            })
                            .collect()
                    })
                    .collect();
                let mut ok = true;
                for (r, row) in m.iter_mut().enumerate() {
                    for c in cols.clone() {
                        let k = format!("{key}/{r}/{c}");
                        match (
                            self.read_num(&k, self.text(&k), scale(field)),
                            row.get_mut(c),
                        ) {
                            (Ok(v), Some(slot)) => *slot = v,
                            (Ok(_), None) => {}
                            (Err(e), _) => {
                                ok = false;
                                self.fail(&field.label, &k, &e);
                            }
                        }
                    }
                }
                let identity = m.iter().enumerate().all(|(r, row)| {
                    row.iter()
                        .enumerate()
                        .all(|(c, v)| v.as_f64() == Some(if r == c { 1.0 } else { 0.0 }))
                });
                if ok && identity && self.source.pointer(&key).is_none() {
                    // The format's default stays absent, as it was.
                    remove(out, &key);
                } else if ok {
                    let rows = m.into_iter().map(Value::Array).collect();
                    set(out, &key, Value::Array(rows));
                }
            }
            Kind::Variant { variants, absent } => {
                let chosen = self.text(&format!("{key}#")).to_owned();
                let Some(var) = variants.iter().find(|v| v.name == chosen) else {
                    if *absent == Absent::Ask {
                        let k = format!("{key}#");
                        return self.fail(&field.label, &k, "required: choose one");
                    }
                    // A value this editor does not offer (from a file) stays as it is, as the
                    // field says ("not editable here"); nothing chosen leaves the value out.
                    if chosen.is_empty() {
                        remove(out, &key);
                    }
                    return;
                };
                // A variant that is not chosen takes its kept values with it.
                for other in variants.iter().filter(|v| v.name != chosen) {
                    for sub in &other.fields {
                        if let Kind::Kept { at } = &sub.kind {
                            remove(out, at);
                        }
                    }
                }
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
            Kind::Strings { options } => {
                let words: Vec<&str> = words_of(&s).collect();
                if let Some(other) = words
                    .iter()
                    .find(|w| !options.is_empty() && !options.iter().any(|o| o == *w))
                {
                    return self.fail(
                        &field.label,
                        &key,
                        &format!("`{other}` is not one of {}", options.join(", ")),
                    );
                }
                let list = words.into_iter().map(Value::from).collect();
                set(out, &key, Value::Array(list));
            }
            Kind::WordOr { word, fields } => {
                if self.text(&format!("{key}#")) == "true" {
                    return set(out, &key, Value::String(word.clone()));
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
            Kind::SizedBox { around } => self.build_sized(field, &key, around, out),
            Kind::CornerBox { .. } => self.build_corner_box(field, &key, out),
            Kind::SizedCylinder { around } => self.build_cylinder(field, &key, around, out),
            Kind::List { fields, .. } => {
                let n = self.count(&key);
                if n == 0 {
                    return remove(out, &key);
                }
                // Each item keeps what the form does not show of it; a new one starts empty.
                let old = out.pointer(&key).and_then(Value::as_array).cloned();
                let items = (0..n)
                    .map(|i| {
                        let was = self.text(&format!("{key}/{i}#")).parse::<usize>().ok();
                        old.as_ref()
                            .zip(was)
                            .and_then(|(a, j)| a.get(j))
                            .filter(|v| v.is_object())
                            .cloned()
                            .unwrap_or_else(|| Value::Object(Map::new()))
                    })
                    .collect();
                set(out, &key, Value::Array(items));
                for i in 0..n {
                    let item = format!("{key}/{i}");
                    for sub in fields {
                        self.build_field(sub, &item, out);
                    }
                }
            }
        }
    }

    /// The placement of sized box `key` that could not be worked out when it was loaded (the
    /// part's box was not known), worked out now that it is, as if it had been loaded.
    fn settle(&mut self, key: &str, around: &Around) {
        let (Around::Part(b), Some((lo, hi))) =
            (around, stock_size::corners(self.source.pointer(key)))
        else {
            return;
        };
        for i in 0..3 {
            let k = format!("{key}/at/{i}");
            if self.values.get(&k).is_some_and(String::is_empty) {
                let at = stock_size::placement_of((lo[i], hi[i]), (b.min[i], b.max[i]), i);
                self.set_loaded(&k, at.name().to_owned());
            }
        }
    }

    /// Writes sized box `key` ([`Kind::SizedBox`]) into `out`: the axes whose size or
    /// placement changed are worked out again, the others keep their numbers.
    fn build_sized(&mut self, field: &Field, key: &str, around: &Around, out: &mut Value) {
        self.settle(key, around);
        let old = out.pointer(key).cloned();
        let corners = stock_size::corners(old.as_ref());
        let mut sizes = [None; 3];
        for (i, size) in sizes.iter_mut().enumerate() {
            let k = format!("{key}/size/{i}");
            match self
                .read_num(&k, self.text(&k), scale(field))
                .map(|v| v.as_f64())
            {
                Ok(Some(x)) => *size = Some(x),
                Ok(None) => self.fail(&field.label, &k, "not a number"),
                Err(e) => self.fail(&field.label, &k, &e),
            }
        }
        let mut sides: [Option<(Value, Value)>; 3] = [None, None, None];
        for i in 0..3 {
            let (sk, ak) = (format!("{key}/size/{i}"), format!("{key}/at/{i}"));
            if let Some((lo, hi)) = corners
                && !self.touched(&sk)
                && !self.touched(&ak)
            {
                // As loaded: the value's own numbers, exactly.
                let n = |c: &[f64; 3], end: &str| {
                    old.as_ref()
                        .and_then(|b| b.pointer(&format!("/{end}/{i}")))
                        .cloned()
                        .unwrap_or_else(|| number(c[i]))
                };
                sides[i] = Some((n(&lo, "min"), n(&hi, "max")));
                continue;
            }
            let Some(size) = sizes[i] else { continue };
            let keep = corners.map_or(0.0, |(lo, _)| lo[i]);
            let at = At::from_name(self.text(&ak));
            let place = stock_size::LABELS[i];
            let (at, part) = match (around, at) {
                (Around::NoPart, _) | (_, Some(At::Custom)) => (At::Custom, (0.0, 0.0)),
                (Around::Part(b), Some(at)) => (at, (b.min[i], b.max[i])),
                (Around::Unknown(why), _) => {
                    self.fail(place, &ak, &format!("the part's box is not known: {why}"));
                    continue;
                }
                (_, None) => {
                    self.fail(place, &ak, "required: choose one");
                    continue;
                }
            };
            let (lo, hi) = stock_size::span(size, at, part, keep);
            if !(lo.is_finite() && hi.is_finite()) {
                self.fail(
                    &field.label,
                    &sk,
                    "the stock's sides are not finite numbers",
                );
                continue;
            }
            sides[i] = Some((number(lo), number(hi)));
        }
        let [Some(x), Some(y), Some(z)] = sides else {
            return;
        };
        let (lo, hi): (Vec<Value>, Vec<Value>) = [x, y, z].into_iter().unzip();
        set(out, &format!("{key}/min"), Value::Array(lo));
        set(out, &format!("{key}/max"), Value::Array(hi));
    }

    /// Writes corner box `key` ([`Kind::CornerBox`]) into `out`: as loaded, number for number,
    /// while its corner and sizes are; else the corner and the corner plus the sizes.
    fn build_corner_box(&mut self, field: &Field, key: &str, out: &mut Value) {
        let keys = corner_box_keys(key);
        let old = out.pointer(key);
        if stock_size::corners(old).is_some() && !keys.iter().any(|k| self.differs(k)) {
            return;
        }
        let Kind::CornerBox { position } = &field.kind else {
            return;
        };
        let unit = theme::split_unit(&field.label).1;
        let at_label = with_unit(position, unit.map(|u| format!("({u})")).as_deref());
        let mut lo = [0.0; 3];
        let mut hi = [0.0; 3];
        let mut ok = true;
        for i in 0..3 {
            let (ak, sk) = (format!("{key}/at/{i}"), format!("{key}/size/{i}"));
            let at = self.read_num(&ak, self.text(&ak), scale(field));
            let size = self.read_num(&sk, self.text(&sk), scale(field));
            match at.map(|v| v.as_f64()) {
                Ok(Some(x)) => lo[i] = x,
                Ok(None) => {
                    self.fail(&at_label, &ak, "not a number");
                    ok = false;
                }
                Err(e) => {
                    self.fail(&at_label, &ak, &e);
                    ok = false;
                }
            }
            match size.map(|v| v.as_f64()) {
                Ok(Some(x)) if x > 0.0 => hi[i] = x,
                Ok(Some(_)) => {
                    self.fail(&field.label, &sk, "above 0");
                    ok = false;
                }
                Ok(None) => {
                    self.fail(&field.label, &sk, "not a number");
                    ok = false;
                }
                Err(e) => {
                    self.fail(&field.label, &sk, &e);
                    ok = false;
                }
            }
        }
        if !ok {
            return;
        }
        let max: [f64; 3] = [0, 1, 2].map(|i| lo[i] + hi[i]);
        if max.iter().any(|x| !x.is_finite()) {
            self.fail(
                &field.label,
                &keys[3],
                "the box's sides are not finite numbers",
            );
            return;
        }
        let arr = |p: [f64; 3]| Value::Array(p.into_iter().map(round_number).collect());
        set(out, &format!("{key}/min"), arr(lo));
        set(out, &format!("{key}/max"), arr(max));
    }

    /// Writes sized cylinder `key` ([`Kind::SizedCylinder`]) into `out`: as loaded when its
    /// axis, diameter and length are (and always for an axis along none of X, Y and Z), else
    /// worked out from them, its centre over the part's box's.
    fn build_cylinder(&mut self, field: &Field, key: &str, around: &Around, out: &mut Value) {
        let old = out.pointer(key).cloned();
        let ak = format!("{key}/axis");
        let axis = self.text(&ak).to_owned();
        if axis == "other" {
            return;
        }
        let keys = cylinder_keys(key);
        if old.is_some() && !keys.iter().any(|k| self.touched(k)) {
            return;
        }
        let mut read = |k: &str, what: &str| -> Option<f64> {
            match self
                .read_num(k, self.text(k), scale(field))
                .map(|v| v.as_f64())
            {
                Ok(Some(x)) if x > 0.0 => Some(x),
                Ok(Some(_)) => {
                    self.fail(&field.label, k, &format!("the {what} must be above 0"));
                    None
                }
                Ok(None) => {
                    self.fail(&field.label, k, "not a number");
                    None
                }
                Err(e) => {
                    self.fail(&field.label, k, &e);
                    None
                }
            }
        };
        let d = read(&keys[1], "diameter");
        let len = read(&keys[2], "length");
        let i = match axis.as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => {
                self.fail(CYLINDER_AXIS, &ak, "required: choose X, Y or Z");
                return;
            }
        };
        let centre = match around {
            Around::Part(b) => [0, 1, 2].map(|k| (b.min[k] + b.max[k]) / 2.0),
            Around::NoPart => {
                let c = old.as_ref().and_then(|c| c.get("center"));
                [0, 1, 2].map(|k| {
                    c.and_then(|c| c.get(k))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                })
            }
            Around::Unknown(why) => {
                self.fail(
                    CYLINDER_AXIS,
                    &ak,
                    &format!("the part's box is not known: {why}"),
                );
                return;
            }
        };
        let (Some(d), Some(len)) = (d, len) else {
            return;
        };
        // An axis left as loaded keeps its own vector; a new one is the positive unit vector.
        let vector = match old.as_ref().and_then(|c| c.get("axis")) {
            Some(a) if !self.touched(&ak) => a.clone(),
            _ => {
                let mut u = [0.0; 3];
                u[i] = 1.0;
                Value::Array(u.into_iter().map(number).collect())
            }
        };
        set(out, &format!("{key}/axis"), vector);
        set(
            out,
            &format!("{key}/center"),
            Value::Array(centre.into_iter().map(round_number).collect()),
        );
        set(out, &format!("{key}/radius"), number(d / 2.0));
        set(out, &format!("{key}/length"), number(len));
    }

    fn fail(&mut self, label: &str, key: &str, message: &str) {
        if self.text(key).is_empty() {
            self.missing.insert(key.to_owned(), label.to_owned());
        }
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
        if let Some((k, _)) = self.sized_key(pointer) {
            return Some(k);
        }
        for b in &self.cylinders {
            let at = |end: &str| {
                pointer
                    .strip_prefix(b.as_str())
                    .is_some_and(|r| r.starts_with(end))
            };
            if at("/radius") {
                return Some(format!("{b}/size/0"));
            }
            if at("/length") {
                return Some(format!("{b}/size/1"));
            }
            if at("/axis") || at("/center") {
                return Some(format!("{b}/axis"));
            }
        }
        // A corner box's corners ([`Kind::CornerBox`]): `min` marks the corner, `max` the
        // sizes, of the axis named or else of X.
        for (end, row) in [("/min", "at"), ("/max", "size")] {
            let Some(i) = pointer.rfind(end) else {
                continue;
            };
            let (base, rest) = pointer.split_at(i);
            let axis = match rest.strip_prefix(end) {
                Some("") => Some(0),
                Some(r) => r.strip_prefix('/').and_then(|a| a.parse::<usize>().ok()),
                None => None,
            };
            if let Some(a) = axis.filter(|a| *a < 3) {
                let k = format!("{base}/{row}/{a}");
                if self.values.contains_key(&format!("{base}/at/0")) && self.values.contains_key(&k)
                {
                    return Some(k);
                }
            }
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

    /// The size field that shows `pointer` when it names a corner of a [`Kind::SizedBox`] (or
    /// a number of one): the size of its axis, or for the whole corner the first axis whose
    /// size is not above 0 (X when none is). With it, whether that size is not above 0.
    fn sized_key(&self, pointer: &str) -> Option<(String, bool)> {
        let not_above_0 = |k: &str| self.text(k).parse::<f64>().is_ok_and(|x| x <= 0.0);
        for b in &self.sized {
            let Some(rest) = pointer.strip_prefix(b.as_str()) else {
                continue;
            };
            let mut t = rest.split('/');
            if t.next() != Some("") {
                continue;
            }
            let axis = match (t.next(), t.next()) {
                (Some("min" | "max"), Some(i)) => match i.parse::<usize>() {
                    Ok(i) if i < 3 => i,
                    _ => continue,
                },
                (Some("min" | "max"), None) => (0..3)
                    .find(|&i| not_above_0(&format!("{b}/size/{i}")))
                    .unwrap_or(0),
                _ => continue,
            };
            let key = format!("{b}/size/{axis}");
            let low = not_above_0(&key);
            return Some((key, low));
        }
        None
    }

    /// The words a problem the validator found at `pointer` is shown with beside its field:
    /// its own, except at a corner of a [`Kind::SizedBox`] whose size there is not above 0,
    /// where the validator's "max is not above min" is said as the size it is about (the UI
    /// shows no corners, M2c.3).
    pub fn mark_text(&self, pointer: &str, message: &str) -> String {
        match self.sized_key(pointer) {
            Some((_, true)) => format!("must be above 0 {}", self.units.length()),
            _ => message.to_owned(),
        }
    }

    /// Marks the field at `pointer` with `note` and focuses it when it is next drawn. Returns
    /// whether the form has such a field.
    pub fn locate(&mut self, pointer: &str, note: &str) -> bool {
        let Some(key) = self.field_key(pointer) else {
            return false;
        };
        self.errors.insert(key.clone(), note.to_owned());
        self.focus = Some(key);
        self.reveal = false;
        true
    }

    /// Scrolls to the field at `pointer` when it is next drawn, opening a collapsed
    /// "Advanced" section that holds it, without marking or focusing it (a node of the job
    /// tree under a setup, M2b.17). Returns whether the form has such a field.
    pub fn reveal(&mut self, pointer: &str) -> bool {
        let Some(key) = self.field_key(pointer) else {
            return false;
        };
        self.focus = Some(key);
        self.reveal = true;
        true
    }

    /// Focuses `response` and scrolls to it when it is the field to focus.
    fn take_focus(&mut self, key: &str, response: &egui::Response) {
        if response.has_focus() {
            self.held = Some(key.to_owned());
        }
        if self.focus.as_deref() == Some(key) {
            if self.reveal {
                response.scroll_to_me(Some(egui::Align::TOP));
            } else {
                response.request_focus();
                response.scroll_to_me(Some(egui::Align::Center));
                self.focused = Some(key.to_owned());
            }
            self.focus = None;
            self.reveal = false;
        }
    }

    /// Draws the fields; `salt` keeps widget ids apart between forms. A field to focus that is
    /// not drawn (in a variant not chosen) is not focused later.
    pub fn ui(&mut self, ui: &mut Ui, salt: &str, fields: &[Field]) {
        // In the form's units (M2c.5).
        let fields = &units::localise(fields, self.units);
        // The fields' hints only while the preferences show hints (M2c.4); they are in the
        // labels' tooltips (M2d.3).
        let quiet;
        let fields = if crate::prefs::hints_shown(ui.ctx()) {
            fields
        } else {
            quiet = without_hints(fields);
            &quiet
        };
        self.hover = None;
        self.held = None;
        for field in fields {
            self.field_ui(ui, salt, field, "");
        }
        if self.hover.is_none() {
            self.hover = self.held.take();
        }
        theme::clear_reset(ui);
        self.focus = None;
    }

    /// Notes whether the row `rect` of the value field `key` is under the pointer
    /// ([`Form::hover`]; without one it is the field with the keyboard focus), and highlights
    /// it in `slot`, a shape reserved behind it, while it is the row to highlight
    /// ([`Form::lit`]).
    fn link_row(&mut self, ui: &Ui, key: &str, rect: egui::Rect, slot: egui::layers::ShapeIdx) {
        if ui.rect_contains_pointer(rect) {
            self.hover = Some(key.to_owned());
        }
        if self.lit.as_deref() == Some(key) {
            let rect = rect.expand2(egui::vec2(2.0, 1.0));
            let bar = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
            let shapes = vec![
                egui::Shape::rect_filled(rect, 3.0, theme::color::SELECTION),
                egui::Shape::rect_filled(bar, 1.0, theme::color::ACCENT_STROKE),
            ];
            ui.painter().set(slot, egui::Shape::Vec(shapes));
        }
    }

    /// Puts field `field` at `key` back to its saved value (M2g.5, its reset arrow): every
    /// value it holds (a choice and the chosen variant's fields, a switch and its group, a
    /// list and its items, a point's parts, a matrix's own columns) as it was loaded. It runs
    /// no command; the field's problems go with its value.
    pub(crate) fn reset_field(&mut self, field: &Field, key: &str) {
        match &field.kind {
            Kind::Section { .. } | Kind::Request { .. } | Kind::Buttons(_) => {}
            Kind::Matrix { rows, cols, .. } => {
                let keys: Vec<String> = (0..*rows)
                    .flat_map(|r| cols.clone().map(move |c| format!("{key}/{r}/{c}")))
                    .collect();
                self.reset_keys(&keys);
            }
            Kind::SizedBox { .. } => {
                let keys: Vec<String> = (0..3).map(|i| format!("{key}/size/{i}")).collect();
                self.reset_keys(&keys);
            }
            Kind::SizedCylinder { .. } => self.reset_keys(&cylinder_keys(key)),
            Kind::CornerBox { .. } => self.reset_keys(&corner_box_keys(key)),
            _ => self.reset_under(key),
        }
    }

    /// Values `keys` back to their saved ones ([`Form::reset_field`]).
    pub(crate) fn reset_keys(&mut self, keys: &[String]) {
        for k in keys {
            match self
                .saved_key(k)
                .and_then(|then| self.loaded.get(&then).cloned())
            {
                Some(v) => {
                    self.values.insert(k.clone(), v);
                }
                None => {
                    self.values.remove(k);
                }
            }
            self.forget_problems(|e| e == k);
        }
    }

    /// Every value at `key` or under it back to the saved ones ([`Form::reset_field`]); a
    /// list item's field from the item it was when loaded. A field that was not there has no
    /// saved value to go back to and stays as it is.
    fn reset_under(&mut self, key: &str) {
        let Some(then) = self.saved_key(key) else {
            return;
        };
        let back: Vec<(String, String)> = self
            .loaded
            .iter()
            .filter_map(|(k, v)| {
                let rest = k.strip_prefix(then.as_str()).filter(|r| under(r))?;
                Some((format!("{key}{rest}"), v.clone()))
            })
            .collect();
        let inside = |k: &str| k.strip_prefix(key).is_some_and(under);
        self.values.retain(|k, _| !inside(k));
        self.values.extend(back);
        self.forget_problems(inside);
    }

    /// Drops the problems of the fields whose keys `which` names.
    fn forget_problems(&mut self, which: impl Fn(&str) -> bool) {
        self.errors.retain(|k, _| !which(k));
        self.problems.retain(|(k, _)| !which(k));
        self.missing.retain(|k, _| !which(k));
    }

    /// The error of `key` as shown under its field.
    fn error_text(&self, key: &str) -> Option<String> {
        self.errors.get(key).map(|e| format!("⚠ {e}"))
    }

    /// The line under field `key`: its note, and where its value came from while it is the
    /// value that came from there. Its hint is in its label's tooltip (M2d.3).
    fn hint_text(&self, field: &Field, key: &str) -> Option<String> {
        // A variant's value is its choice and its fields: its source holds while none of them
        // changed since it was loaded (a new setup's origin from the preferences, M2i.12).
        let kept = |v: &str| match &field.kind {
            Kind::Variant { absent, variants } => {
                self.text(&format!("{key}#")) == v.trim()
                    && self
                        .variant_note(field, key, absent, variants, "none")
                        .is_none()
            }
            _ => self.text(key) == v.trim(),
        };
        let source = self
            .sources
            .get(key)
            .filter(|(v, _)| kept(v))
            .map(|(_, s)| s.as_str());
        // The note, where its value came from and its second unit always.
        let own = field.note.as_deref();
        let hint = match (own, source) {
            (Some(h), Some(s)) => Some(format!("{h} · {s}")),
            (Some(h), None) => Some(h.to_owned()),
            (None, Some(s)) => Some(s.to_owned()),
            (None, None) => None,
        };
        // The value in its second unit first, live (M2b.20): the typed value, else the default
        // the empty field stands for.
        let also = field.also.and_then(|a| {
            let own = theme::split_unit(&field.label).1?;
            let typed = self.text(key);
            match a.text(typed, own) {
                Some(t) => Some(t),
                None if typed.is_empty() => {
                    let d = a.text(field.placeholder.as_deref()?, own)?;
                    Some(format!("default {d}"))
                }
                None => None,
            }
        });
        match (also, hint) {
            (Some(a), Some(h)) => Some(format!("{a} · {h}")),
            (a, h) => a.or(h),
        }
    }

    /// Whether a field under `field` (at `base`) has an error: a collapsed section holding one
    /// opens.
    fn has_error(&self, field: &Field, base: &str) -> bool {
        self.holds(field, base, |k| self.errors.contains_key(k))
    }

    /// Whether a field under `field` (at `base`) has a key for which `is` holds.
    fn holds(&self, field: &Field, base: &str, is: impl Fn(&str) -> bool + Copy) -> bool {
        let key = format!("{base}{}", field.ptr);
        match &field.kind {
            Kind::Section { fields, .. } => fields.iter().any(|f| self.holds(f, base, is)),
            // Only its own columns: another field may edit the others.
            Kind::Matrix { rows, cols, .. } => {
                (0..*rows).any(|r| cols.clone().any(|c| is(&format!("{key}/{r}/{c}"))))
            }
            _ => {
                let (sub, choice) = (format!("{key}/"), format!("{key}#"));
                let keys = self.errors.keys().chain(self.focus.iter());
                keys.filter(|k| is(k))
                    .any(|k| *k == key || k.starts_with(&sub) || k.starts_with(&choice))
            }
        }
    }

    /// The corner picker of variant field `field` at `key`, while the variant `chosen` is
    /// nothing yet, its corner or its top centre: a click chooses the variant and, for a
    /// corner, sets its three sides. Returns whether it stands in for the chosen variant's
    /// fields (the corner's side choices, whose errors it shows under it).
    fn picker_ui(
        &mut self,
        ui: &mut Ui,
        salt: &str,
        key: &str,
        p: &CornerPicker,
        chosen: &str,
        variants: &[Variant],
    ) -> bool {
        let is_center = p.top_center.as_deref() == Some(chosen);
        if !(chosen.is_empty() || chosen == p.corner || is_center) {
            return false;
        }
        let vbase = format!("{key}/{}", escape(&p.corner));
        let side = |f: &Form, axis: &str| f.text(&format!("{vbase}/{axis}")).to_owned();
        let current = if is_center {
            Some(Spot::TopCenter)
        } else if chosen == p.corner {
            Spot::corner(&side(self, "x"), &side(self, "y"), &side(self, "z"))
        } else {
            None
        };
        let id = egui::Id::unique(format!("{salt}{key}/picker"));
        let mut clicked = None;
        let r = ui
            .indent(format!("{salt}{key}/picker-indent"), |ui| {
                let (r, c) = corner_picker::picker(ui, id, current, p.top_center.is_some());
                clicked = c;
                theme::hint(ui, corner_picker::picked_text(current));
                r
            })
            .inner;
        let ckey = format!("{key}#");
        self.left |= clicked.is_some();
        match clicked {
            Some(Spot::Corner { x, y, z }) => {
                self.values.insert(ckey, p.corner.clone());
                for (axis, v) in [("x", x), ("y", y), ("z", z)] {
                    self.values.insert(format!("{vbase}/{axis}"), v.to_owned());
                }
            }
            Some(Spot::TopCenter) => {
                if let Some(c) = &p.top_center {
                    self.values.insert(ckey, c.clone());
                }
            }
            None => {}
        }
        // The corner's fields are drawn by the picker: their errors go under it, and a field
        // to focus there focuses the picture.
        if let Some(var) = variants.iter().find(|v| v.name == p.corner) {
            for sub in &var.fields {
                let k = format!("{vbase}{}", sub.ptr);
                if chosen == p.corner
                    && let Some(e) = self.error_text(&k)
                {
                    ui.colored_label(theme::color::ERROR, e);
                }
                self.take_focus(&k, &r);
            }
        }
        chosen == p.corner
    }

    fn row<'a>(
        field: &'a Field,
        label: &'a str,
        hint: Option<&'a str>,
        error: Option<&'a str>,
    ) -> FieldRow<'a> {
        let mut row = FieldRow::new(label).error(error);
        row.hint = hint;
        row.about = field.hint.as_deref();
        row.tooltip = field.tooltip.as_deref();
        row
    }

    /// Draws `field` at `base` on its own, for a caller that lays a form's fields out itself
    /// (the library window's table of feeds, M2i.5); `field` is in the form's units
    /// ([`units::localise`]).
    pub(crate) fn field_at(&mut self, ui: &mut Ui, salt: &str, field: &Field, base: &str) {
        self.field_ui(ui, salt, field, base);
    }

    /// Draws `field` at `base`; a click on its reset arrow (M2g.5) puts its saved value back
    /// once it is drawn.
    fn field_ui(&mut self, ui: &mut Ui, salt: &str, field: &Field, base: &str) {
        if self.off(field, base) {
            return;
        }
        let value = matches!(
            field.kind,
            Kind::Num { .. } | Kind::Int { .. } | Kind::Text { .. } | Kind::Bool | Kind::Choice(_)
        );
        // A value field's row, with a shape behind it for its highlight ([`Form::link_row`]).
        let row = value.then(|| (ui.painter().add(egui::Shape::Noop), ui.cursor().min.y));
        self.field_ui_once(ui, salt, field, base);
        if let Some((slot, top)) = row {
            let bottom = ui.cursor().min.y - ui.spacing().item_spacing.y;
            let (left, right) = (ui.max_rect().left(), ui.max_rect().right());
            let rect = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom));
            self.link_row(ui, &format!("{base}{}", field.ptr), rect, slot);
        }
        let (name, _) = theme::split_unit(&field.label);
        if !name.is_empty() && theme::take_reset(ui, name) {
            self.reset_field(field, &format!("{base}{}", field.ptr));
        }
    }

    fn field_ui_once(&mut self, ui: &mut Ui, salt: &str, field: &Field, base: &str) {
        let key = format!("{base}{}", field.ptr);
        let hint = self.hint_text(field, &key);
        let hint = hint.as_deref();
        match &field.kind {
            Kind::Num { required } | Kind::Int { required } | Kind::Text { required } => {
                let mut shown = match (required, &field.placeholder) {
                    (true, _) => "required",
                    (false, Some(p)) => p.as_str(),
                    (false, None) => "default",
                };
                // A default too long for the field is shown whole under it, the field saying
                // "default" (M2b.20: nothing cut short).
                let unit = theme::split_unit(&field.label).1.is_some();
                let longer;
                let hint = if theme::fits(ui, shown, theme::field_width(ui, unit) - 10.0) {
                    hint
                } else {
                    longer = match hint {
                        Some(h) => format!("Empty: {shown} · {h}"),
                        None => format!("Empty: {shown}"),
                    };
                    shown = "default";
                    Some(longer.as_str())
                };
                let error = self.error_text(&key);
                let note = self.note(&key, |was| saved_text(field, was, *required));
                let row = Self::row(field, &field.label, hint, error.as_deref())
                    .required(*required)
                    .changed(note.as_deref());
                let mut s = self.values.get(&key).cloned().unwrap_or_default();
                let r = theme::field_row(ui, row, |ui, w| {
                    theme::text_edit(ui, &mut s, &field.label, shown, w)
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&key, &r);
                self.left |= r.lost_focus();
                self.values.insert(key, s);
            }
            Kind::Bool => {
                let mut b = self.text(&key) == "true";
                let error = self.error_text(&key);
                let note = self.note(&key, on_off);
                let row =
                    Self::row(field, &field.label, hint, error.as_deref()).changed(note.as_deref());
                let r = check_row(ui, row, &field.label, &mut b);
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&key, &r);
                if r.changed() {
                    self.values.insert(key, b.to_string());
                    self.left = true;
                }
            }
            Kind::Choice(options) => {
                let current = self.text(&key).to_owned();
                let mut chosen = current.clone();
                let default = field.placeholder.as_deref().unwrap_or("default");
                let required = !options.iter().any(String::is_empty);
                let shown = match (current.is_empty(), required) {
                    (false, _) => field.words(&current),
                    (true, true) => "choose one",
                    (true, false) => default,
                };
                let error = self.error_text(&key);
                let note = self.note(&key, |was| match (was.is_empty(), required) {
                    (false, _) => field.words(was).to_owned(),
                    (true, true) => "not chosen".to_owned(),
                    // The words the empty choice shows ("default (Climb)").
                    (true, false) => match &field.placeholder {
                        Some(p) if p.starts_with("default") => p.clone(),
                        Some(p) => format!("{p} (the default)"),
                        None => "the default".to_owned(),
                    },
                });
                let row = Self::row(field, &field.label, hint, error.as_deref())
                    .required(required)
                    .changed(note.as_deref());
                let options: Vec<(String, &str)> = options
                    .iter()
                    .map(|o| {
                        let text = if o.is_empty() {
                            default
                        } else {
                            field.words(o)
                        };
                        (o.clone(), text)
                    })
                    .collect();
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{key}");
                    combo(ui, &id, &field.label, shown, w, &options, &mut chosen)
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&key, &r);
                if chosen != current {
                    self.values.insert(key.clone(), chosen);
                    self.left = true;
                }
            }
            Kind::IntList { one, many, .. } => {
                // Read only (M2d.1): what is chosen, never a typed list.
                let error = self.error_text(&key);
                // The change mark of M2d.5 names what was chosen before, in the summary's words.
                let note = self.note(&key, |was| crate::labels::chosen_summary(was, one, many));
                let row =
                    Self::row(field, &field.label, hint, error.as_deref()).changed(note.as_deref());
                let summary = crate::labels::chosen_summary(self.text(&key), one, many);
                let r = theme::field_row(ui, row, |ui, w| {
                    ui.add_sized(
                        [w, ui.spacing().interact_size.y],
                        egui::Label::new(egui::RichText::new(summary).color(theme::color::TEXT))
                            .wrap(),
                    )
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&key, &r);
            }
            // Kept, never shown.
            Kind::Kept { .. } => {}
            Kind::Request { why_not } => {
                let row = Self::row(field, "", hint, None);
                let r = theme::field_row(ui, row, |ui, _| {
                    let b = theme::ActionButton::new(&field.label).icon(Icon::ViewIso);
                    let r = ui.add_enabled(why_not.is_none(), b);
                    match (why_not, &field.tooltip) {
                        (Some(why), _) => r.on_disabled_hover_text(why.as_str()),
                        (None, Some(tip)) => r.on_hover_text(tip.as_str()),
                        (None, None) => r,
                    }
                });
                if r.clicked() {
                    self.requested = Some(field.label.clone());
                }
            }
            Kind::Buttons(buttons) => {
                if buttons.is_empty() && hint.is_none() {
                    return;
                }
                let row = Self::row(field, "", hint, None);
                let mut pressed = None;
                theme::field_row(ui, row, |ui, _| {
                    ui.horizontal_wrapped(|ui| {
                        for b in buttons {
                            let button = theme::ActionButton::new(&b.text)
                                .icon(b.icon)
                                .named(&b.name);
                            let r = ui.add_enabled(b.why_not.is_none(), button);
                            let r = match &b.why_not {
                                Some(why) => r.on_disabled_hover_text(why.as_str()),
                                None => r.on_hover_text(b.tooltip.as_str()),
                            };
                            if r.clicked() {
                                pressed = Some(b.name.clone());
                            }
                        }
                    })
                });
                if pressed.is_some() {
                    self.pressed = pressed;
                }
            }
            Kind::Nums { n, required } => {
                let names: &[&str] = if *n == 2 {
                    &["min", "max"]
                } else {
                    &["x", "y", "z", "w"]
                };
                let keys: Vec<String> = (0..*n).map(|i| format!("{key}/{i}")).collect();
                self.parts_ui(ui, field, hint, *required, names, &keys);
            }
            Kind::Matrix { rows, cols, .. } if cols.len() == 1 => {
                // One column (a part's move): its rows side by side, as a point.
                let c = cols.start;
                let keys: Vec<String> = (0..*rows).map(|r| format!("{key}/{r}/{c}")).collect();
                self.parts_ui(ui, field, hint, true, &["x", "y", "z", "w"], &keys);
            }
            Kind::Matrix { rows, cols, .. } => {
                let (name, unit) = theme::split_unit(&field.label);
                let keys: Vec<String> = (0..*rows)
                    .flat_map(|r| cols.clone().map(move |c| (r, c)))
                    .map(|(r, c)| format!("{key}/{r}/{c}"))
                    .collect();
                // The matrix as saved, row by row: "1 0 0; 0 1 0; 0 0 1".
                let note = keys.iter().any(|k| self.differs(k)).then(|| {
                    let rows: Vec<String> = (0..*rows)
                        .map(|r| {
                            let row: Vec<&str> = cols
                                .clone()
                                .map(|c| {
                                    let k = format!("{key}/{r}/{c}");
                                    self.saved(&k).filter(|s| !s.is_empty()).unwrap_or("empty")
                                })
                                .collect();
                            row.join(" ")
                        })
                        .collect();
                    format!("{CHANGED}: was {}", with_unit(&rows.join("; "), unit))
                });
                let tip = field.block_tip(name);
                theme::block_label(ui, name, &tip, note.as_deref());
                let gap = ui.spacing().item_spacing.x;
                let n = cols.len().max(1) as f32;
                let each = ((ui.available_width() - gap * (n - 1.0)) / n).max(30.0);
                for r in 0..*rows {
                    ui.horizontal(|ui| {
                        for c in cols.clone() {
                            let label = format!("{} row {} column {}", field.label, r + 1, c + 1);
                            let k = format!("{key}/{r}/{c}");
                            let mut s = self.values.get(&k).cloned().unwrap_or_default();
                            let note = self.note(&k, |was| part_text(was, unit));
                            let r = ui
                                .scope(|ui| {
                                    if note.is_some() {
                                        theme::tint_changed(ui);
                                    }
                                    theme::text_edit(ui, &mut s, &label, "", each)
                                })
                                .inner;
                            let r = describe(ui, r, note.as_deref(), field);
                            self.take_focus(&k, &r);
                            self.left |= r.lost_focus();
                            self.values.insert(k, s);
                        }
                    });
                }
                for r in 0..*rows {
                    for c in cols.clone() {
                        if let Some(e) = self.error_text(&format!("{key}/{r}/{c}")) {
                            ui.colored_label(theme::color::ERROR, e);
                        }
                    }
                }
                if let Some(h) = hint {
                    theme::hint(ui, h);
                }
            }
            Kind::Variant { absent, variants } => {
                let ckey = format!("{key}#");
                let current = self.text(&ckey).to_owned();
                let known = current.is_empty() || variants.iter().any(|v| v.name == current);
                let error = self.error_text(&ckey);
                let required = *absent == Absent::Ask;
                let row = Self::row(field, &field.label, hint, error.as_deref()).required(required);
                if !known {
                    // A value this editor does not offer (from a file): shown, kept as it is.
                    theme::field_row(ui, row, |ui, _| {
                        ui.label(format!("{} (not editable here)", field.words(&current)));
                    });
                    return;
                }
                let mut chosen = current.clone();
                let none = field.placeholder.as_deref().unwrap_or("none");
                let note = self.variant_note(field, &key, absent, variants, none);
                let row = row.changed(note.as_deref());
                let shown = match (current.is_empty(), absent) {
                    (false, _) => field.words(&current),
                    (true, Absent::Ask) => "choose one",
                    (true, _) => none,
                };
                let mut options: Vec<(String, &str)> = Vec::new();
                if *absent == Absent::Omit {
                    options.push((String::new(), none));
                }
                let loaded = self.loaded.get(&ckey).cloned().unwrap_or_default();
                options.extend(
                    variants
                        .iter()
                        .filter(|v| !v.retired || v.name == loaded)
                        .map(|v| (v.name.clone(), field.words(&v.name))),
                );
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{ckey}");
                    combo(ui, &id, &field.label, shown, w, &options, &mut chosen)
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&ckey, &r);
                if chosen != current {
                    self.values.insert(ckey.clone(), chosen.clone());
                    self.left = true;
                }
                if let Some(p) = &field.picker
                    && self.picker_ui(ui, salt, &key, p, &chosen, variants)
                {
                    return;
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
                let note = self.note(&ckey, |was| field.words(was).to_owned());
                let row =
                    Self::row(field, &field.label, hint, error.as_deref()).changed(note.as_deref());
                let options: Vec<(String, &str)> = variants
                    .iter()
                    .map(|v| (v.name.clone(), field.words(&v.name)))
                    .collect();
                let r = theme::field_row(ui, row, |ui, w| {
                    let id = format!("{salt}{ckey}");
                    let shown = field.words(&current);
                    combo(ui, &id, &field.label, shown, w, &options, &mut chosen)
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&ckey, &r);
                if chosen != current {
                    self.values.insert(ckey.clone(), chosen.clone());
                    self.left = true;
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
                    let error = self.error_text(&ckey);
                    let note = self.note(&ckey, on_off);
                    let row = Self::row(field, &field.label, hint, error.as_deref())
                        .changed(note.as_deref());
                    let r = check_row(ui, row, &field.label, &mut on);
                    let r = describe(ui, r, note.as_deref(), field);
                    self.take_focus(&ckey, &r);
                    if r.changed() {
                        self.values.insert(ckey, on.to_string());
                        self.left = true;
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
            Kind::Strings { options } if options.is_empty() => {
                let error = self.error_text(&key);
                let note = self.note(&key, |was| match was {
                    "" => "none".to_owned(),
                    was => was.to_owned(),
                });
                let row =
                    Self::row(field, &field.label, hint, error.as_deref()).changed(note.as_deref());
                let mut s = self.values.get(&key).cloned().unwrap_or_default();
                let r = theme::field_row(ui, row, |ui, w| {
                    theme::text_edit(ui, &mut s, &field.label, "none", w)
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&key, &r);
                self.left |= r.lost_focus();
                self.values.insert(key, s);
            }
            Kind::Strings { options } => {
                let mut chosen: Vec<String> =
                    words_of(self.text(&key)).map(str::to_owned).collect();
                let error = self.error_text(&key);
                let note = self.note(&key, |was| match was {
                    "" => "none".to_owned(),
                    was => was.to_owned(),
                });
                let (name, _) = theme::split_unit(&field.label);
                for (i, option) in options.iter().enumerate() {
                    let label = format!("{name}: {}", field.words(option));
                    // The field's problem and its change stand on its first row; the rows
                    // have no reset arrows of their own.
                    let first = i == 0;
                    let mut row = Self::row(
                        field,
                        &label,
                        hint.filter(|_| first),
                        error.as_deref().filter(|_| first),
                    )
                    .changed(note.as_deref().filter(|_| first));
                    row.reset = false;
                    let mut on = chosen.iter().any(|c| c == option);
                    let r = check_row(ui, row, &label, &mut on);
                    let r = describe(ui, r, note.as_deref().filter(|_| first), field);
                    if first {
                        self.take_focus(&key, &r);
                    }
                    if r.changed() {
                        chosen.retain(|c| c != option);
                        if on {
                            chosen.push(option.clone());
                        }
                        self.values.insert(key.clone(), chosen.join(", "));
                        self.left = true;
                    }
                }
            }
            Kind::WordOr { fields, .. } => {
                let ckey = format!("{key}#");
                let mut on = self.text(&ckey) == "true";
                let error = self.error_text(&ckey);
                let note = self.note(&ckey, on_off);
                let row =
                    Self::row(field, &field.label, hint, error.as_deref()).changed(note.as_deref());
                let r = check_row(ui, row, &field.label, &mut on);
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&ckey, &r);
                if r.changed() {
                    self.values.insert(ckey, on.to_string());
                    self.left = true;
                }
                if !on {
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
                let revealed = self
                    .focus
                    .clone()
                    .is_some_and(|f| self.holds(field, base, |k| k == f.as_str()));
                let open = *advanced && (self.has_error(field, base) || revealed);
                // Shown on the header while it is folded (M2d.5).
                let mut inside = Vec::new();
                if *advanced {
                    self.changed_labels(fields, base, &mut inside);
                }
                let note = (!inside.is_empty()).then(|| format!("{INSIDE}: {}", inside.join(", ")));
                let draw = |ui: &mut Ui| {
                    for sub in fields {
                        self.field_ui(ui, salt, sub, base);
                    }
                };
                if *advanced {
                    let id = format!("{salt}{key}/{title}");
                    theme::advanced_labelled(ui, &field.label, id, open, note.as_deref(), draw);
                } else {
                    theme::group(ui, title, draw);
                }
            }
            Kind::SizedBox { around } => self.sized_ui(ui, salt, field, &key, hint, around),
            Kind::SizedCylinder { around } => {
                self.cylinder_ui(ui, salt, field, &key, hint, around);
            }
            Kind::CornerBox { position } => {
                let keys = corner_box_keys(&key);
                let unit = theme::split_unit(&field.label).1;
                let mut at = field.clone();
                at.label = with_unit(position, unit.map(|u| format!("({u})")).as_deref());
                at.hint = None;
                self.parts_ui(ui, &at, None, true, &["x", "y", "z"], &keys[..3]);
                self.parts_ui(ui, field, hint, true, &["x", "y", "z"], &keys[3..]);
            }
            Kind::List { item, fields } => {
                let (name, _) = theme::split_unit(&field.label);
                let note = self.list_note(&key, item);
                let tip = field.block_tip(name);
                theme::block_label(ui, name, &tip, note.as_deref());
                if let Some(h) = hint {
                    theme::hint(ui, h);
                }
                if let Some(e) = self.error_text(&key) {
                    ui.colored_label(theme::color::ERROR, e);
                }
                let mut remove = None;
                for i in 0..self.count(&key) {
                    let item_key = format!("{key}/{i}");
                    let title = format!("{} {}", capitalised(item), i + 1);
                    theme::group(ui, &title, |ui| {
                        // A problem with the item as a whole.
                        if let Some(e) = self.error_text(&format!("{item_key}#")) {
                            ui.colored_label(theme::color::ERROR, e);
                        }
                        for sub in fields {
                            self.field_ui(ui, salt, sub, &item_key);
                        }
                        if theme::icon_button(ui, Icon::Remove, &format!("Remove {item} {}", i + 1))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.remove_item(&key, i);
                }
                if theme::icon_button(ui, Icon::Add, &format!("Add {item}")).clicked() {
                    self.add_item(&key, fields);
                }
            }
        }
    }

    /// Sized box `key` ([`Kind::SizedBox`]): its sizes side by side, then where the part sits
    /// along each axis, and under them what the part's box is (or why it is not known). Without
    /// a part in the job there is nothing to place against, and no placement is shown.
    fn sized_ui(
        &mut self,
        ui: &mut Ui,
        salt: &str,
        field: &Field,
        key: &str,
        hint: Option<&str>,
        around: &Around,
    ) {
        self.settle(key, around);
        let keys: Vec<String> = (0..3).map(|i| format!("{key}/size/{i}")).collect();
        self.parts_ui(ui, field, hint, true, &["x", "y", "z"], &keys);
        if *around != Around::NoPart {
            for (i, label) in stock_size::LABELS.iter().enumerate() {
                let k = format!("{key}/at/{i}");
                let current = self.text(&k).to_owned();
                let mut chosen = current.clone();
                let mut options: Vec<(String, &str)> = At::choices(i)
                    .into_iter()
                    .map(|a| (a.name().to_owned(), a.words(i)))
                    .collect();
                if current == At::Custom.name() {
                    options.push((current.clone(), At::Custom.words(i)));
                }
                let shown = At::from_name(&current).map_or("not known yet", |a| a.words(i));
                let error = self.error_text(&k);
                let note = self.note(&k, |was| {
                    At::from_name(was)
                        .map_or("not known yet", |a| a.words(i))
                        .to_owned()
                });
                let mut row = FieldRow::new(label)
                    .error(error.as_deref())
                    .required(true)
                    .changed(note.as_deref());
                row.tooltip = Some(PLACEMENT_TIP);
                let r = theme::field_row(ui, row, |ui, w| {
                    combo(
                        ui,
                        &format!("{salt}{k}"),
                        label,
                        shown,
                        w,
                        &options,
                        &mut chosen,
                    )
                });
                let r = describe(ui, r, note.as_deref(), field);
                self.take_focus(&k, &r);
                if chosen != current {
                    self.values.insert(k.clone(), chosen);
                    self.left = true;
                }
                if theme::take_reset(ui, label) {
                    self.reset_keys(&[k]);
                }
            }
        }
        if let Around::Part(b) = around {
            self.fit_ui(ui, field, key, b);
        }
        theme::hint(ui, stock_size::around_text(around, self.units));
    }

    /// Sized cylinder `key` ([`Kind::SizedCylinder`]): its axis from X, Y and Z, its diameter
    /// and length side by side, and under them what the part's box is. A loaded axis along
    /// none of X, Y and Z is shown as it is, with why it is not edited here.
    fn cylinder_ui(
        &mut self,
        ui: &mut Ui,
        salt: &str,
        field: &Field,
        key: &str,
        hint: Option<&str>,
        around: &Around,
    ) {
        let ak = format!("{key}/axis");
        let current = self.text(&ak).to_owned();
        if current == "other" {
            let v = self.source.pointer(key).cloned().unwrap_or(Value::Null);
            let row = FieldRow::new(CYLINDER_AXIS)
                .error(Some("⚠ along none of X, Y and Z: not editable here"));
            theme::field_row(ui, row, |ui, _| {
                ui.label(format!(
                    "axis {}, centre {}, radius {}, length {}",
                    v["axis"], v["center"], v["radius"], v["length"]
                ));
            });
            theme::hint(
                ui,
                "Round stock along an axis other than X, Y or Z is kept as the file has it; \
                 choose another stock shape to change it.",
            );
            return;
        }
        let mut chosen = current.clone();
        let options: Vec<(String, &str)> = ["x", "y", "z"]
            .into_iter()
            .zip(["Along X", "Along Y", "Along Z"])
            .map(|(n, w)| (n.to_owned(), w))
            .collect();
        let shown = options
            .iter()
            .find(|(n, _)| *n == current)
            .map_or("choose one", |(_, w)| *w);
        let error = self.error_text(&ak);
        let note = self.note(&ak, |was| was.to_uppercase());
        let mut row = FieldRow::new(CYLINDER_AXIS)
            .error(error.as_deref())
            .required(true)
            .changed(note.as_deref());
        row.tooltip = Some(
            "The cylinder's axis, along X, Y or Z of the job frame; its centre is over the \
             centre of the part's box, its length along the axis.",
        );
        let r = theme::field_row(ui, row, |ui, w| {
            combo(
                ui,
                &format!("{salt}{ak}"),
                CYLINDER_AXIS,
                shown,
                w,
                &options,
                &mut chosen,
            )
        });
        let r = describe(ui, r, note.as_deref(), field);
        self.take_focus(&ak, &r);
        if chosen != current {
            self.values.insert(ak.clone(), chosen);
            self.left = true;
        }
        let keys = cylinder_keys(key);
        self.parts_ui(ui, field, hint, true, &["diameter", "length"], &keys[1..]);
        theme::hint(ui, stock_size::around_text(around, self.units));
    }

    /// *Fit to part* (M2h.7) under sized box `key`: one margin, and a button that sets each
    /// size to the part's box `b` plus the margin on both sides and centres the part along
    /// every axis, so the margin lies on every side. A part without thickness (a drawing,
    /// M2l.5) fills X and Y only: Z keeps the thickness typed, and the drawing lies on the
    /// stock's top face. The margin is the form's own, loaded as the one last used in this
    /// session ([`crate::prefs::new_job::margin`]); the job keeps only the box it gives.
    fn fit_ui(&mut self, ui: &mut Ui, field: &Field, key: &str, b: &Bounds) {
        let unit = theme::split_unit(&field.label).1.unwrap_or("mm");
        let label = format!("{FIT_MARGIN} ({unit})");
        let mkey = format!("{key}/margin");
        // The margin is the form's own: loaded as the one last used, else the preferences'
        // (M2i.12), else 0, so it changes nothing until it is used.
        if !self.values.contains_key(&mkey) {
            let mm = crate::prefs::new_job::margin(ui.ctx());
            self.set_loaded(&mkey, self.units.num(mm));
        }
        let flat = b.max[2] <= b.min[2];
        let mut text = self.values.get(&mkey).cloned().unwrap_or_default();
        let error = self.error_text(&mkey);
        let mut row = FieldRow::new(&label).error(error.as_deref());
        row.tooltip = Some(if flat {
            "Added on every side of the drawing's outline when you press Fit to part, in X \
             and Y. The thickness stays as you type it. Not negative; 0 is the drawing's \
             outline itself."
        } else {
            "Added on every side of the part's box when you press Fit to part: X and Y each \
             side, Z top and bottom. Not negative; 0 is the part's box itself."
        });
        let mut pressed = false;
        theme::field_row(ui, row, |ui, w| {
            ui.horizontal(|ui| {
                theme::text_edit(ui, &mut text, &label, "0", (w - 110.0).max(60.0));
                let b = theme::ActionButton::new(FIT_TO_PART);
                let tip = if flat {
                    "Sets X and Y to the drawing's outline plus the margin on every side, the \
                     drawing centred and on the stock's top face; Z keeps the thickness"
                } else {
                    "Sets X, Y and Z to the part's box plus the margin on every side, the \
                     part centred in the stock"
                };
                pressed = ui.add(b).on_hover_text(tip).clicked();
            });
        });
        self.values.insert(mkey.clone(), text.clone());
        if !pressed {
            return;
        }
        let f = scale(field).unwrap_or(1.0);
        let margin = match text.trim().parse::<f64>() {
            Ok(m) if m.is_finite() && m >= 0.0 => m * f,
            _ => {
                self.errors.insert(mkey, "a number, 0 or more".to_owned());
                return;
            }
        };
        self.errors.remove(&mkey);
        crate::prefs::new_job::set_last_margin(ui.ctx(), margin);
        let axes = if flat { 0..2 } else { 0..3 };
        for i in axes {
            let mm = b.max[i] - b.min[i] + 2.0 * margin;
            let k = format!("{key}/size/{i}");
            let shown = match scale(field) {
                Some(f) => units::trimmed(mm / f, units::INCH_DECIMALS),
                None => stock_size::size_text(mm),
            };
            self.exact.remove(&k);
            self.values.insert(k, shown);
            self.values
                .insert(format!("{key}/at/{i}"), At::Centre.name().to_owned());
        }
        if flat {
            self.values
                .insert(format!("{key}/at/2"), At::Max.name().to_owned());
        }
        self.left = true;
    }

    /// The parts of a point, a range or a matrix column side by side, each with its name
    /// before it; in the field column when they fit there, else on a line of their own under
    /// the label. `keys` are the parts' value keys, in order.
    fn parts_ui(
        &mut self,
        ui: &mut Ui,
        field: &Field,
        hint: Option<&str>,
        required: bool,
        names: &[&str],
        keys: &[String],
    ) {
        let n = keys.len();
        let shown = if required { "required" } else { "default" };
        let error = keys.iter().find_map(|k| self.error_text(k));
        let unit = theme::split_unit(&field.label).1;
        // The dot and the note on the row, the tint on each changed part (M2d.5).
        let note = self.parts_note(names, keys, unit);
        let notes: Vec<Option<String>> = keys
            .iter()
            .map(|k| self.note(k, |was| part_text(was, unit)))
            .collect();
        let mut row = Self::row(field, &field.label, hint, error.as_deref())
            .required(required)
            .changed(note.as_deref());
        row.tint = false;
        let mut texts: Vec<String> = keys
            .iter()
            .map(|k| self.values.get(k).cloned().unwrap_or_default())
            .collect();
        let parts = |ui: &mut Ui, w: f32, texts: &mut Vec<String>| {
            let mut responses = Vec::new();
            ui.spacing_mut().item_spacing.x = 3.0;
            let count = names.len().min(n).max(1) as f32;
            let each = ((w - 3.0 * (count - 1.0)) / count - 14.0).max(24.0);
            for (i, axis) in names.iter().take(n).enumerate() {
                if let Some(t) = texts.get_mut(i) {
                    let small = egui::RichText::new(*axis)
                        .size(theme::size::SMALL)
                        .color(theme::color::HINT);
                    ui.label(small);
                    let label = format!("{} {axis}", field.label);
                    // "required" or "default" where it fits; a part too narrow for it shows
                    // none (the label's dot, or the hint, says it), never a cut word (M2b.20).
                    let shown = if theme::fits(ui, shown, each - 10.0) {
                        shown
                    } else {
                        ""
                    };
                    let note = notes.get(i).and_then(Option::as_deref);
                    let r = ui
                        .scope(|ui| {
                            if note.is_some() {
                                theme::tint_changed(ui);
                            }
                            theme::text_edit(ui, t, &label, shown, each)
                        })
                        .inner;
                    responses.push(describe(ui, r, note, field));
                }
            }
            responses
        };
        let column = theme::field_width(ui, row.unit.is_some());
        let responses = if column / n.max(1) as f32 >= 50.0 {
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
        for (k, r) in keys.iter().zip(&responses) {
            self.take_focus(k, r);
            self.left |= r.lost_focus();
        }
        for (k, t) in keys.iter().zip(texts) {
            self.values.insert(k.clone(), t);
        }
    }

    /// Marks the field that shows the value at `pointer` with `message` (a problem the job's
    /// validator found there); `label` names it in [`Form::problems`]. Returns `false` when no
    /// field of the form shows that value: the caller shows the problem elsewhere, never
    /// drops it.
    pub fn mark(&mut self, fields: &[Field], pointer: &str, message: &str) -> bool {
        let Some(key) = self.field_key(pointer) else {
            return false;
        };
        let fields = &units::localise(fields, self.units);
        let label = label_of(fields, "", &key).unwrap_or_else(|| pointer.to_owned());
        let message = &self.mark_text(pointer, message);
        // Several problems at one field are all shown.
        let text = match self.errors.get(&key) {
            Some(e) if e != message => format!("{e}; {message}"),
            _ => message.to_owned(),
        };
        self.errors.insert(key.clone(), text);
        self.problems.push((key, format!("{label}: {message}")));
        true
    }
}

/// How the note of a changed field starts (M2d.5): "Changed: was 2 mm".
pub(crate) const CHANGED: &str = "Changed";

/// Whether `rest`, what follows a field's key in another key, puts that key under the field:
/// nothing, a choice or switch (`#`), or a pointer below it (`/`).
fn under(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with('/') || rest.starts_with('#')
}

/// How the note of a folded section holding changed fields starts (M2d.5): "Changed fields
/// inside: Step down, Entry".
pub(crate) const INSIDE: &str = "Changed fields inside";

/// The note of a changed field that was not there when the form was loaded (a field of an
/// added list item).
pub(crate) const NEW_NOTE: &str = "Changed: new, not saved yet";

/// How many of the value's units one unit of `field`'s label is, for a field the form shows
/// in other units than the value's (inches of a value in mm, M2c.5); `None` for the others.
fn scale(field: &Field) -> Option<f64> {
    units::to_mm_factor(theme::split_unit(&field.label).1).filter(|f| *f != 1.0)
}

/// `text` with `unit` after it.
fn with_unit(text: &str, unit: Option<&str>) -> String {
    match unit {
        Some(u) => format!("{text} {u}"),
        None => text.to_owned(),
    }
}

/// A saved switch: "on" or "off".
fn on_off(was: &str) -> String {
    if was == "true" { "on" } else { "off" }.to_owned()
}

/// A saved part of a point or matrix, with its unit; "empty" for none.
fn part_text(was: &str, unit: Option<&str>) -> String {
    match was {
        "" => "empty".to_owned(),
        w => with_unit(w, unit),
    }
}

/// The saved text of a number or text field, with its unit: an empty one says what it stood
/// for (the default the field showed).
fn saved_text(field: &Field, was: &str, required: bool) -> String {
    let unit = theme::split_unit(&field.label).1;
    if !was.is_empty() {
        return with_unit(was, unit);
    }
    match (&field.placeholder, required) {
        (_, true) => "empty".to_owned(),
        (Some(p), false) if p.parse::<f64>().is_ok() => {
            format!("empty (the default: {})", with_unit(p, unit))
        }
        (Some(p), false) => format!("empty (the default: {p})"),
        (None, false) => "empty (the default)".to_owned(),
    }
}

/// `r` marked as changed with `note` ([`theme::mark_changed`]), and described by what field
/// `about` means (its hint, M2d.3: the note in its label's tooltip reaches screen readers as
/// the field's description).
fn describe(ui: &Ui, r: egui::Response, note: Option<&str>, about: &Field) -> egui::Response {
    theme::describe_field(ui, r, note, about.hint.as_deref())
}

/// `fields` without their hints, in sections, variants, groups and lists too: the preferences
/// hide them (M2c.4).
fn without_hints(fields: &[Field]) -> Vec<Field> {
    fields
        .iter()
        .map(|f| {
            let mut f = f.clone();
            f.hint = None;
            match &mut f.kind {
                Kind::Section { fields, .. }
                | Kind::Group { fields, .. }
                | Kind::WordOr { fields, .. }
                | Kind::List { fields, .. } => *fields = without_hints(fields),
                Kind::Variant { variants, .. } | Kind::Tagged { variants, .. } => {
                    for v in variants.iter_mut() {
                        v.fields = without_hints(&v.fields);
                    }
                }
                _ => {}
            }
            f
        })
        .collect()
}

/// The label of a [`Kind::SizedCylinder`]'s axis choice (M2h.6).
pub(crate) const CYLINDER_AXIS: &str = "Cylinder axis";

/// The value keys of sized cylinder `key`: its axis, diameter and length.
fn cylinder_keys(key: &str) -> [String; 3] {
    [
        format!("{key}/axis"),
        format!("{key}/size/0"),
        format!("{key}/size/1"),
    ]
}

/// The name of the job frame's axis `a` lies along (`x`, `y` or `z`, either sense), if any.
fn cylinder_axis(a: &Value) -> Option<&'static str> {
    let c: Vec<f64> = a
        .as_array()?
        .iter()
        .map(Value::as_f64)
        .collect::<Option<_>>()?;
    let [x, y, z] = c.as_slice() else {
        return None;
    };
    match (*x != 0.0, *y != 0.0, *z != 0.0) {
        (true, false, false) => Some("x"),
        (false, true, false) => Some("y"),
        (false, false, true) => Some("z"),
        _ => None,
    }
}

/// `x` rounded to the stock's grid ([`stock_size::GRID`]), as a JSON number.
fn round_number(x: f64) -> Value {
    number((x / stock_size::GRID).round() * stock_size::GRID)
}

/// The label of *Fit to part*'s margin (M2h.7), before its unit.
const FIT_MARGIN: &str = "Fit margin";

/// *Fit to part*'s button (M2h.7).
pub(crate) const FIT_TO_PART: &str = "Fit to part";

/// The tooltip of a [`Kind::SizedBox`]'s placement choices.
const PLACEMENT_TIP: &str = "Where the part sits in the stock along this axis of the job frame: \
     left, front or bottom puts the part's low side on the stock's, right, back or top its high \
     side, centred its middle on the stock's middle. Custom: the stock keeps where it is, and a \
     new size grows it from its left, front or bottom side.";

/// The value keys of corner box `key` ([`Kind::CornerBox`]): its corner's X, Y and Z, then
/// its sizes'.
fn corner_box_keys(key: &str) -> Vec<String> {
    let at = (0..3).map(|i| format!("{key}/at/{i}"));
    at.chain((0..3).map(|i| format!("{key}/size/{i}")))
        .collect()
}

/// The label of the field whose value key is `key` (fields at `base`).
fn label_of(fields: &[Field], base: &str, key: &str) -> Option<String> {
    for f in fields {
        let k = format!("{base}{}", f.ptr);
        if matches!(f.kind, Kind::SizedBox { .. })
            && let Some(rest) = key.strip_prefix(&format!("{k}/"))
        {
            // The placement's choices have labels of their own.
            let place = rest
                .strip_prefix("at/")
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| stock_size::LABELS.get(i));
            return Some(place.map_or_else(|| f.label.clone(), |l| (*l).to_owned()));
        }
        if let Kind::CornerBox { position } = &f.kind
            && let Some(rest) = key.strip_prefix(&format!("{k}/"))
        {
            if rest.starts_with("at/") {
                let unit = theme::split_unit(&f.label).1;
                return Some(with_unit(
                    position,
                    unit.map(|u| format!("({u})")).as_deref(),
                ));
            }
            return Some(f.label.clone());
        }
        let own = key == k
            || key == format!("{k}#")
            || (key.starts_with(&format!("{k}/"))
                && matches!(f.kind, Kind::Nums { .. } | Kind::Matrix { .. }));
        let inner = match &f.kind {
            Kind::Section { fields, .. } => label_of(fields, base, key),
            Kind::Group { fields, .. } | Kind::WordOr { fields, .. } => label_of(fields, &k, key),
            Kind::Tagged { variants, .. } => {
                variants.iter().find_map(|v| label_of(&v.fields, &k, key))
            }
            Kind::Variant { variants, .. } => variants
                .iter()
                .find_map(|v| label_of(&v.fields, &format!("{k}/{}", escape(&v.name)), key)),
            Kind::List { fields, .. } => key
                .strip_prefix(&format!("{k}/"))
                .and_then(|r| r.split(['/', '#']).next())
                .and_then(|i| label_of(fields, &format!("{k}/{i}"), key)),
            _ => None,
        };
        if let Some(l) = inner {
            return Some(l);
        }
        if own && !matches!(f.kind, Kind::Section { .. }) {
            return Some(f.label.clone());
        }
    }
    None
}

/// Every field of `fields`, depth first, with whether it lies under an "Advanced" section:
/// sections, variants' bodies, groups and list items included.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn walk(fields: &[Field], advanced: bool, f: &mut dyn FnMut(&Field, bool)) {
    for field in fields {
        f(field, advanced);
        match &field.kind {
            Kind::Section {
                fields,
                advanced: a,
                ..
            } => walk(fields, advanced || *a, f),
            Kind::Group { fields, .. }
            | Kind::WordOr { fields, .. }
            | Kind::List { fields, .. } => walk(fields, advanced, f),
            Kind::Variant { variants, .. } | Kind::Tagged { variants, .. } => {
                for v in variants {
                    walk(&v.fields, advanced, f);
                }
            }
            _ => {}
        }
    }
}

/// The words of a [`Kind::Strings`] value as typed: separated by commas or spaces.
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', ' ']).filter(|w| !w.is_empty())
}

/// `preset` gives "Preset".
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|first| first.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// A check box in the field column, its label in the label column; returns its response.
fn check_row(ui: &mut Ui, row: FieldRow<'_>, label: &str, on: &mut bool) -> egui::Response {
    theme::field_row(ui, row, |ui, _| {
        let r = ui.add(egui::Checkbox::without_text(on));
        let (label, value) = (label.to_owned(), *on);
        r.widget_info(move || {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, value, label.clone())
        });
        r
    })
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
        // A choice too long for the field wraps, never cut short (M2b.20).
        .wrap()
        .show_ui(ui, |ui| {
            for (value, text) in options {
                ui.selectable_value(chosen, value.clone(), *text);
            }
        });
    let (label, shown) = (label.to_owned(), shown.to_owned());
    r.response.widget_info(move || {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label.clone());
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

/// A finite number as a JSON number (a non-finite one, which the callers rule out, as 0).
fn number(x: f64) -> Value {
    serde_json::Number::from_f64(x).map_or(Value::from(0), Value::Number)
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
