//! The defaults of new operations (M2i.11, D120): the retract policy, the entry (M2l.18), the
//! lead-in and lead-out, the allowances and the stepover as a share of the tool's diameter that
//! a new operation's editor starts with.
//!
//! They are kept in the preferences as the optional object `new_operation` (an additive key of
//! `pathcraft.prefs/1`; a file without it gives none): `{"retract": "full" | "keep_down",
//! "entry": "plunge" | {"ramp": {"angle"}} | {"helix": {"r", "angle"}}, "lead_in": {"arc":
//! {"r"}} | {"line": {"length"}}, "lead_out": …, "allowance_xy", "allowance_z", "stepover"}`,
//! every member optional, lengths in mm, angles in degrees, in the job format's own
//! encodings. A value that is not what its member holds is a start-up notice and that default is
//! not set.
//!
//! A default goes only into a new operation whose form has its field: a retract not into a
//! drill, a thread or a laser operation (a drill and a thread mill retract fully, a laser must),
//! the entry where the kind's form has one and takes it (an operation that makes its own
//! entries, adaptive clearing, has no entry field and keeps them, D71; an engraving takes no
//! helix), the leads where the kind has them, the stepover share into the stepovers taken as a share of
//! the diameter (facing, pocket, Z-level roughing) and, times the tool's diameter, into a
//! raster's stepover in mm; adaptive clearing's stepover is bound to its engagement target and
//! keeps its own. A tool's feed preset for the stock's material is more particular than the
//! preference, so its stepover goes first. Each field the preferences filled says so under it
//! ([`SOURCE`]) while it keeps the value.
//!
//! The values are the new operation's starting values: *Add the operation* writes them into the
//! job, which holds them from then on. Nothing else reads these preferences, so an operation
//! already in a job, its program and the CLI and MCP never change with them (D120).

use crate::units::Units;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

/// The line under a field whose value came from the preferences.
pub const SOURCE: &str = "from your preferences";

/// The line under the entry's fields while they hold the helix a new pocket or roughing starts
/// with (`pathcraft_engine::new_op`).
pub const HELIX_SOURCE: &str = "the helix a new pocket or roughing starts with";

/// The helix a new operation of `kind` with the tool `entry` (a job tool or a library tool,
/// `{"tool": …}`) starts with, as `op.add` writes it (`pathcraft_engine::new_op`, D155, D164):
/// the form's keys and texts; none for a kind that keeps its own entry (adaptive clearing, D71;
/// a profile plunges) or a tool that may not ramp.
pub(crate) fn default_helix_texts(kind: &str, entry: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if !pathcraft_engine::new_op::takes_helix(&json!({ kind: {} })) {
        return out;
    }
    let Some(tool) =
        entry.and_then(|e| serde_json::from_value::<pathcraft_tool::Tool>(e["tool"].clone()).ok())
    else {
        return out;
    };
    if let Some(pathcraft_engine::new_op::Entry::Helix {
        r,
        angle,
        or_plunge,
    }) = pathcraft_engine::new_op::helix(&tool)
    {
        let at = "/linking/entry";
        out.insert(format!("{at}#"), "helix".to_owned());
        // Exact: the form shows them in its units and writes them back as they are.
        out.insert(format!("{at}/helix/r"), r.to_string());
        out.insert(format!("{at}/helix/angle"), angle.to_string());
        out.insert(format!("{at}/helix/or_plunge"), or_plunge.to_string());
    }
    out
}

/// The longest lead or allowance kept, in mm; a longer one is no machining value.
pub const MAX_LENGTH_MM: f64 = 1000.0;

/// The dialog's fields, by their accessibility labels (the lengths' units follow).
pub const RETRACT: &str = "Default retract";
pub const ENTRY: &str = "Default entry";
pub const ENTRY_ANGLE: &str = "Default entry angle";
pub const ENTRY_RADIUS: &str = "Default helix radius";
pub const LEAD_IN: &str = "Default lead-in";
pub const LEAD_IN_SIZE: &str = "Default lead-in size";
pub const LEAD_OUT: &str = "Default lead-out";
pub const LEAD_OUT_SIZE: &str = "Default lead-out size";
pub const ALLOWANCE_XY: &str = "Default allowance XY";
pub const ALLOWANCE_Z: &str = "Default allowance Z";
pub const STEPOVER: &str = "Default stepover (× Ø)";

/// The choice that sets no default: the kind's own.
pub const KIND_DEFAULT: &str = "The operation's own";

/// How a new operation moves between cuts: the job format's `linking.retract` that are
/// implemented (`minimum` is not, linking refuses it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetractPref {
    Full,
    KeepDown,
}

impl RetractPref {
    pub const ALL: [RetractPref; 2] = [RetractPref::Full, RetractPref::KeepDown];

    /// Its value in the job format and the preferences.
    pub fn key(self) -> &'static str {
        match self {
            RetractPref::Full => "full",
            RetractPref::KeepDown => "keep_down",
        }
    }

    fn of_key(key: &str) -> Option<RetractPref> {
        RetractPref::ALL.into_iter().find(|r| r.key() == key)
    }
}

/// How a new operation goes down into material: the job format's `linking.entry` (mm and
/// degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EntryPref {
    Plunge,
    /// A ramp at this angle.
    Ramp {
        angle: f64,
    },
    /// A helix of radius `r` at `angle`.
    Helix {
        r: f64,
        angle: f64,
    },
}

/// Whether `x` is an entry's angle: above 0 and at most 90 degrees, as the job format takes it.
fn angle_ok(x: f64) -> bool {
    x.is_finite() && x > 0.0 && x <= 90.0
}

impl EntryPref {
    /// The choice's value: the job format's variant.
    pub fn key(self) -> &'static str {
        match self {
            EntryPref::Plunge => "plunge",
            EntryPref::Ramp { .. } => "ramp",
            EntryPref::Helix { .. } => "helix",
        }
    }

    /// As the job format writes it.
    pub fn to_value(self) -> Value {
        match self {
            EntryPref::Plunge => json!("plunge"),
            EntryPref::Ramp { angle } => json!({ "ramp": { "angle": angle } }),
            EntryPref::Helix { r, angle } => json!({ "helix": { "r": r, "angle": angle } }),
        }
    }

    fn from_value(v: &Value) -> Option<EntryPref> {
        if v.as_str() == Some("plunge") {
            return Some(EntryPref::Plunge);
        }
        let o = v.as_object().filter(|o| o.len() == 1)?;
        let (key, inner) = o.iter().next()?;
        let body = inner.as_object()?;
        let angle = body.get("angle")?.as_f64().filter(|a| angle_ok(*a))?;
        match (key.as_str(), body.len()) {
            ("ramp", 1) => Some(EntryPref::Ramp { angle }),
            ("helix", 2) => {
                let r = body.get("r")?.as_f64().filter(|r| length_ok(*r, false))?;
                Some(EntryPref::Helix { r, angle })
            }
            _ => None,
        }
    }

    /// Whether an operation of `kind` takes it where its form has an entry: an engraving has
    /// no room for a helix (the validator refuses one).
    fn taken_by(self, kind: &str) -> bool {
        !(kind == "engrave" && matches!(self, EntryPref::Helix { .. }))
    }

    /// The form's keys it fills and their values as the job format writes them.
    fn filled(self) -> Vec<(String, String)> {
        let at = "/linking/entry";
        let mut out = vec![(format!("{at}#"), self.key().to_owned())];
        match self {
            EntryPref::Plunge => {}
            EntryPref::Ramp { angle } => {
                out.push((format!("{at}/ramp/angle"), crate::status_bar::mm(angle)));
            }
            EntryPref::Helix { r, angle } => {
                out.push((format!("{at}/helix/r"), crate::status_bar::mm(r)));
                out.push((format!("{at}/helix/angle"), crate::status_bar::mm(angle)));
            }
        }
        out
    }
}

/// A lead-in or lead-out, as the job format's `linking.lead_in` holds it (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LeadPref {
    /// A tangent arc of this radius.
    Arc(f64),
    /// A tangent line of this length.
    Line(f64),
}

impl LeadPref {
    /// The choice's value: the job format's variant.
    pub fn key(self) -> &'static str {
        match self {
            LeadPref::Arc(_) => "arc",
            LeadPref::Line(_) => "line",
        }
    }

    /// Its radius or length, mm.
    pub fn size(self) -> f64 {
        match self {
            LeadPref::Arc(x) | LeadPref::Line(x) => x,
        }
    }

    fn of(key: &str, size: f64) -> Option<LeadPref> {
        match key {
            "arc" => Some(LeadPref::Arc(size)),
            "line" => Some(LeadPref::Line(size)),
            _ => None,
        }
    }

    /// The member its size is in.
    fn member(self) -> &'static str {
        match self {
            LeadPref::Arc(_) => "r",
            LeadPref::Line(_) => "length",
        }
    }

    /// As the job format writes it.
    pub fn to_value(self) -> Value {
        json!({ self.key(): { self.member(): self.size() } })
    }

    fn from_value(v: &Value) -> Option<LeadPref> {
        let o = v.as_object().filter(|o| o.len() == 1)?;
        let (key, inner) = o.iter().next()?;
        let body = inner.as_object().filter(|b| b.len() == 1)?;
        let lead = LeadPref::of(key, 1.0)?;
        let size = body
            .get(lead.member())?
            .as_f64()
            .filter(|x| length_ok(*x, false))?;
        LeadPref::of(key, size)
    }
}

/// Whether `x` is a lead's size (above 0) or an allowance (`zero`: at least 0), at most
/// [`MAX_LENGTH_MM`].
fn length_ok(x: f64, zero: bool) -> bool {
    x.is_finite() && x <= MAX_LENGTH_MM && if zero { x >= 0.0 } else { x > 0.0 }
}

/// Whether `x` is a stepover as a share of the diameter: above 0, at most 1.
fn share_ok(x: f64) -> bool {
    x.is_finite() && x > 0.0 && x <= 1.0
}

/// The defaults of new operations; `None` leaves the operation's own.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OpDefaults {
    pub retract: Option<RetractPref>,
    pub entry: Option<EntryPref>,
    pub lead_in: Option<LeadPref>,
    pub lead_out: Option<LeadPref>,
    /// mm.
    pub allowance_xy: Option<f64>,
    /// mm.
    pub allowance_z: Option<f64>,
    /// A share of the tool's diameter.
    pub stepover: Option<f64>,
}

impl OpDefaults {
    /// Whether it sets nothing.
    pub fn is_empty(&self) -> bool {
        *self == OpDefaults::default()
    }

    /// As the preferences keep it: the members that are set.
    pub fn to_value(&self) -> Value {
        let mut o = Map::new();
        if let Some(r) = self.retract {
            o.insert("retract".into(), json!(r.key()));
        }
        if let Some(e) = self.entry {
            o.insert("entry".into(), e.to_value());
        }
        for (key, lead) in [("lead_in", self.lead_in), ("lead_out", self.lead_out)] {
            if let Some(l) = lead {
                o.insert(key.into(), l.to_value());
            }
        }
        for (key, x) in [
            ("allowance_xy", self.allowance_xy),
            ("allowance_z", self.allowance_z),
            ("stepover", self.stepover),
        ] {
            if let Some(x) = x {
                o.insert(key.into(), json!(x));
            }
        }
        Value::Object(o)
    }

    /// Reads the preferences' `new_operation`; what is wrong with a member is a problem, and
    /// that member is not set. Other members are ignored (a later version's).
    pub fn parse(o: &Map<String, Value>, problems: &mut Vec<String>) -> OpDefaults {
        let mut d = OpDefaults::default();
        let mut bad = |what: &str, x: &Value, holds: &str| {
            problems.push(format!(
                "the preferences' default {what} of a new operation is {}, not {holds}; a new \
                 operation starts with its own",
                super::shown(x)
            ));
        };
        if let Some(x) = o.get("retract") {
            match x.as_str().and_then(RetractPref::of_key) {
                Some(r) => d.retract = Some(r),
                None => bad("retract", x, "\"full\" or \"keep_down\""),
            }
        }
        if let Some(x) = o.get("entry") {
            match EntryPref::from_value(x) {
                Some(e) => d.entry = Some(e),
                None => bad(
                    "entry",
                    x,
                    &format!(
                        "\"plunge\", {{\"ramp\": {{\"angle\"}}}} or {{\"helix\": {{\"r\", \
                         \"angle\"}}}}, the angle above 0 and at most 90 degrees, the radius above \
                         0 mm and at most {MAX_LENGTH_MM} mm"
                    ),
                ),
            }
        }
        let lead = format!(
            "{{\"arc\": {{\"r\"}}}} or {{\"line\": {{\"length\"}}}} above 0 mm and at most \
             {MAX_LENGTH_MM} mm"
        );
        for (key, what, slot) in [
            ("lead_in", "lead-in", &mut d.lead_in),
            ("lead_out", "lead-out", &mut d.lead_out),
        ] {
            if let Some(x) = o.get(key) {
                match LeadPref::from_value(x) {
                    Some(l) => *slot = Some(l),
                    None => bad(what, x, &lead),
                }
            }
        }
        let allowance = format!("a length of at least 0 mm and at most {MAX_LENGTH_MM} mm");
        for (key, what, slot) in [
            ("allowance_xy", "allowance XY", &mut d.allowance_xy),
            ("allowance_z", "allowance Z", &mut d.allowance_z),
        ] {
            if let Some(x) = o.get(key) {
                match x.as_f64().filter(|x| length_ok(*x, true)) {
                    Some(v) => *slot = Some(v),
                    None => bad(what, x, &allowance),
                }
            }
        }
        if let Some(x) = o.get("stepover") {
            match x.as_f64().filter(|x| share_ok(*x)) {
                Some(v) => d.stepover = Some(v),
                None => bad(
                    "stepover",
                    x,
                    "a share of the tool diameter above 0, at most 1",
                ),
            }
        }
        d
    }

    /// Puts the defaults that do not depend on the tool into a new operation's `template`,
    /// where the form of an operation of `kind` has their field (`has`, by pointer). Returns
    /// the form's keys they fill with their values as the job format writes them (mm), for the
    /// line under each field ([`SOURCE`]).
    pub(crate) fn apply(
        &self,
        template: &mut Value,
        kind: &str,
        has: &dyn Fn(&str) -> bool,
    ) -> BTreeMap<String, String> {
        let mut filled = BTreeMap::new();
        // A drill and a thread mill retract fully whatever is set; a laser must (the validator).
        let retracts = !matches!(kind, "drill" | "thread" | "laser_line" | "laser_fill");
        if let Some(r) = self.retract
            && retracts
            && has("/linking/retract")
        {
            template["linking"]["retract"] = json!(r.key());
            filled.insert("/linking/retract".to_owned(), r.key().to_owned());
        }
        if let Some(e) = self.entry
            && e.taken_by(kind)
            && has("/linking/entry")
        {
            template["linking"]["entry"] = e.to_value();
            filled.extend(e.filled());
        }
        for (member, lead) in [("lead_in", self.lead_in), ("lead_out", self.lead_out)] {
            let ptr = format!("/linking/{member}");
            if let Some(l) = lead
                && has(&ptr)
            {
                template["linking"][member] = l.to_value();
                filled.insert(
                    format!("{ptr}/{}/{}", l.key(), l.member()),
                    crate::status_bar::mm(l.size()),
                );
            }
        }
        for (member, x) in [
            ("allowance_xy", self.allowance_xy),
            ("allowance_z", self.allowance_z),
        ] {
            let ptr = format!("/heights/{member}");
            if let Some(x) = x
                && has(&ptr)
            {
                template["heights"][member] = json!(x);
                filled.insert(ptr, crate::status_bar::mm(x));
            }
        }
        filled
    }

    /// The stepover the defaults give a new operation of `kind` whose tool has the effective
    /// diameter `d`: form key → value text (as the job format writes it). A share for the
    /// kinds that take one, a length for a raster (none without a diameter), none for the
    /// others.
    pub(crate) fn stepover_for(&self, kind: &str, d: Option<f64>) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let Some(share) = self.stepover else {
            return out;
        };
        let key = format!("/kind/{kind}/stepover");
        match kind {
            "facing" | "pocket" | "zlevel" => {
                out.insert(key, crate::status_bar::mm(share));
            }
            "dropcutter" => {
                if let Some(d) = d.filter(|d| d.is_finite() && *d > 0.0) {
                    out.insert(key, crate::status_bar::mm(share * d));
                }
            }
            _ => {}
        }
        out
    }
}

/// What the dialog shows of the defaults of new operations: the choices' values and the
/// numbers as typed, the lengths in the dialog's units.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct OpDraft {
    /// A [`RetractPref::key`], or empty for the kind's own.
    pub retract: String,
    /// An [`EntryPref::key`], or empty for the kind's own.
    pub entry: String,
    /// The ramp's or helix's angle, degrees.
    pub entry_angle: String,
    /// The helix's radius.
    pub entry_r: String,
    /// A [`LeadPref::key`], or empty for none.
    pub lead_in: String,
    pub lead_in_size: String,
    pub lead_out: String,
    pub lead_out_size: String,
    pub allowance_xy: String,
    pub allowance_z: String,
    pub stepover: String,
}

impl OpDraft {
    pub fn of(d: &OpDefaults, units: Units) -> OpDraft {
        let len = |x: Option<f64>| x.map(|x| units.num(x)).unwrap_or_default();
        OpDraft {
            retract: d.retract.map(|r| r.key().to_owned()).unwrap_or_default(),
            entry: d.entry.map(|e| e.key().to_owned()).unwrap_or_default(),
            entry_angle: match d.entry {
                Some(EntryPref::Ramp { angle } | EntryPref::Helix { angle, .. }) => {
                    crate::units::trimmed(angle, crate::units::MM_DECIMALS)
                }
                _ => String::new(),
            },
            entry_r: match d.entry {
                Some(EntryPref::Helix { r, .. }) => units.num(r),
                _ => String::new(),
            },
            lead_in: d.lead_in.map(|l| l.key().to_owned()).unwrap_or_default(),
            lead_in_size: len(d.lead_in.map(LeadPref::size)),
            lead_out: d.lead_out.map(|l| l.key().to_owned()).unwrap_or_default(),
            lead_out_size: len(d.lead_out.map(LeadPref::size)),
            allowance_xy: len(d.allowance_xy),
            allowance_z: len(d.allowance_z),
            stepover: d
                .stepover
                .map(|x| crate::units::trimmed(x, crate::units::MM_DECIMALS))
                .unwrap_or_default(),
        }
    }

    /// The defaults it shows, lengths read in `units`, or why they cannot be applied.
    pub fn read(&self, units: Units) -> Result<OpDefaults, String> {
        let num = |text: &str, what: &str| -> Result<Option<f64>, String> {
            let t = text.trim();
            if t.is_empty() {
                return Ok(None);
            }
            t.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(Some)
                .ok_or_else(|| format!("The default {what} is not a number"))
        };
        let length = |text: &str, what: &str, zero: bool| -> Result<Option<f64>, String> {
            let Some(x) = num(text, what)? else {
                return Ok(None);
            };
            let mm = units.to_mm(x);
            if length_ok(mm, zero) {
                Ok(Some(mm))
            } else {
                let least = if zero { "at least 0" } else { "above 0" };
                Err(format!(
                    "The default {what} must be {least} and at most {}",
                    units.len(MAX_LENGTH_MM)
                ))
            }
        };
        let lead = |key: &str, size: &str, what: &str| -> Result<Option<LeadPref>, String> {
            if key.is_empty() {
                return Ok(None);
            }
            match length(size, &format!("{what} size"), false)? {
                Some(x) => Ok(LeadPref::of(key, x)),
                None => Err(format!("The default {what} needs its size")),
            }
        };
        let entry = match self.entry.as_str() {
            "" => None,
            "plunge" => Some(EntryPref::Plunge),
            key => {
                let angle = match num(&self.entry_angle, "entry angle")? {
                    Some(a) if angle_ok(a) => a,
                    Some(_) => {
                        return Err(
                            "The default entry angle must be above 0 and at most 90 degrees"
                                .to_owned(),
                        );
                    }
                    None => return Err("The default entry needs its angle".to_owned()),
                };
                match key {
                    "ramp" => Some(EntryPref::Ramp { angle }),
                    "helix" => match length(&self.entry_r, "helix radius", false)? {
                        Some(r) => Some(EntryPref::Helix { r, angle }),
                        None => return Err("The default helix needs its radius".to_owned()),
                    },
                    _ => None,
                }
            }
        };
        let stepover = match num(&self.stepover, "stepover")? {
            None => None,
            Some(x) if share_ok(x) => Some(x),
            Some(_) => {
                return Err(
                    "The default stepover must be above 0 and at most 1 (× the tool diameter)"
                        .to_owned(),
                );
            }
        };
        Ok(OpDefaults {
            retract: RetractPref::of_key(&self.retract),
            entry,
            lead_in: lead(&self.lead_in, &self.lead_in_size, "lead-in")?,
            lead_out: lead(&self.lead_out, &self.lead_out_size, "lead-out")?,
            allowance_xy: length(&self.allowance_xy, "allowance XY", true)?,
            allowance_z: length(&self.allowance_z, "allowance Z", true)?,
            stepover,
        })
    }

    /// The same defaults shown in `to` after `from`: a length typed in mm reads in inches once
    /// the dialog's units change. What does not read stays as typed.
    pub fn convert(&mut self, from: Units, to: Units) {
        for text in [
            &mut self.entry_r,
            &mut self.lead_in_size,
            &mut self.lead_out_size,
            &mut self.allowance_xy,
            &mut self.allowance_z,
        ] {
            if let Ok(x) = text.trim().parse::<f64>()
                && x.is_finite()
            {
                *text = to.num(from.to_mm(x));
            }
        }
    }
}

#[cfg(test)]
mod tests;
