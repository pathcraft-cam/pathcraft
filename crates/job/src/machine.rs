//! Machine definitions, `pathcraft.machine/1` (architecture §5).

use crate::error::DataError;
use crate::error::check_schema;
use crate::error::check_size;
use crate::error::code;
use crate::error::ptr;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub const MACHINE_SCHEMA: &str = "pathcraft.machine/1";

/// A machine: axes, kinematic chain, limits, spindle, tool change and controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// Optional JSON Schema reference for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<String>,
    /// Always `pathcraft.machine/1`.
    pub schema: String,
    pub id: String,
    pub name: String,
    /// Free text. Default: empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    pub axes: Vec<Axis>,
    pub kinematics: Kinematics,
    pub feeds: MachineFeeds,
    pub spindle: Spindle,
    /// The machine's laser, when it has one. Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laser: Option<MachineLaser>,
    pub tool_change: ToolChange,
    pub controller: Controller,
    /// Machine coordinates of each WCS origin, when known; the oracle then checks the envelope in
    /// machine coordinates (architecture §5). Default: none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wcs_hint: BTreeMap<WcsRegister, [f64; 3]>,
}

/// One machine axis (a joint of the kinematic chain).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Axis {
    /// Moves the tool relative to the workpiece along `dir`, from `min` to `max` (mm).
    Linear {
        /// Axis letter: X, Y or Z.
        name: String,
        dir: [f64; 3],
        min: f64,
        max: f64,
        /// mm/min.
        max_feed: f64,
        /// mm/s².
        max_accel: f64,
    },
    /// Turns about the line through `pivot` (machine coordinates) along `dir`, positive by the
    /// right-hand rule.
    Rotary {
        /// Axis letter: A, B or C.
        name: String,
        dir: [f64; 3],
        pivot: [f64; 3],
        range: RotaryRange,
        /// deg/min.
        max_feed: f64,
        /// deg/s².
        max_accel: f64,
        /// The axis is a unit that can be taken off the table (D44): a setup says whether it is
        /// mounted (`rotary_mounted`). Default: false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removable: bool,
        /// The unit's housing and tailstock as a keep-out in machine coordinates (D44), which
        /// does not turn with the part. Default: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<crate::job::FixtureShape>,
    },
}

impl Axis {
    pub fn name(&self) -> &str {
        match self {
            Axis::Linear { name, .. } | Axis::Rotary { name, .. } => name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RotaryRange {
    /// `"continuous"`: unlimited rotation.
    Continuous(Continuous),
    /// Limits in degrees.
    Limited { min: f64, max: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Continuous {
    Continuous,
}

/// The serial chain (architecture §5.1), each side ordered from the machine base outwards.
/// Linear axes are listed on the tool side by G-code convention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kinematics {
    pub part_side: Vec<String>,
    pub tool_side: Vec<String>,
}

/// Feed limits, mm/min.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineFeeds {
    /// Highest feed for cutting moves.
    pub max_cut: f64,
    /// Highest feed for plunges along the tool axis.
    pub max_plunge: f64,
    /// Rapid speed for cycle-time estimates only.
    pub rapid_estimate: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Spindle {
    pub control: SpindleControl,
    pub min_rpm: f64,
    pub max_rpm: f64,
    pub directions: Vec<SpindleDir>,
    /// Seconds to reach speed; the post dwells this long after starting the spindle.
    pub spinup_s: f64,
}

/// A machine's laser: how its controller is told the beam's power, and the power it may be
/// told. Power is a fraction of full power from 0 to 1 (`pathcraft_tool::Laser`, module docs);
/// a move's power has to lie in this range and in the laser head's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineLaser {
    /// The S value that commands full power, as the controller is set up (GRBL's `$30`). A post
    /// writes a power as that fraction of it.
    pub s_full: f64,
    /// Lowest power of a burning move, as a fraction of full power (0 to 1). Default: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub power_min: f64,
    /// Highest power of a burning move, as a fraction of full power (0 to 1). Default: 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub power_max: f64,
}

impl MachineLaser {
    /// Whether `power` may be commanded: 0 (the beam off) or within the machine's range.
    pub fn allows(&self, power: f64) -> bool {
        pathcraft_tool::power_in_range(power, self.power_min, self.power_max)
    }

    /// The S word for `power`, a fraction of full power: `power × s_full`. `None` for a power
    /// outside 0 to 1 or not a number; the range is the caller's check ([`MachineLaser::allows`]).
    pub fn s_value(&self, power: f64) -> Option<f64> {
        (0.0..=1.0).contains(&power).then_some(power * self.s_full)
    }
}

// Exact comparisons: a field is left out of a file only when it holds the default itself.
fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

fn is_one(x: &f64) -> bool {
    *x == 1.0
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpindleControl {
    /// Speed set by the program (S word).
    Pwm,
    /// On and off by the program; speed set by hand.
    OnOff,
    /// Started and set by hand.
    Manual,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SpindleDir {
    Cw,
    Ccw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolChange {
    #[serde(rename = "type")]
    pub kind: ToolChangeKind,
    /// Default: `split_files`, one file per tool (architecture §5).
    #[serde(default)]
    pub procedure: ToolChangeProcedure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolChangeKind {
    Manual,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolChangeProcedure {
    #[default]
    SplitFiles,
    M6,
    M6ThenProbe,
    PauseM0,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Controller {
    /// Dialect id, such as `grbl-1.1`; the engine checks it against the posts it has.
    pub dialect: String,
    /// How closely the line segments the controller cuts an arc into follow the arc, in mm, as
    /// the controller is set up (FluidNC's `arc_tolerance_mm`): the cut arc may lie inside the
    /// programmed one by up to this value, which no program can see. A dialect whose controller
    /// has such a setting needs it stated (D94). Default: not stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc_tolerance_mm: Option<f64>,
    /// Per-machine changes to the dialect. None are defined yet. Default: empty.
    #[serde(default)]
    pub overrides: DialectOverrides,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DialectOverrides {}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum WcsRegister {
    G54,
    G55,
    G56,
    G57,
    G58,
    G59,
}

impl Machine {
    /// Parses and validates a machine file.
    pub fn from_json(text: &str) -> Result<Machine, Vec<DataError>> {
        check_size(text).map_err(|e| vec![e])?;
        check_schema(text, MACHINE_SCHEMA).map_err(|e| vec![e])?;
        let m: Machine = serde_json::from_str(text).map_err(|e| vec![DataError::parse(&e)])?;
        let errs = m.validate("");
        if errs.is_empty() { Ok(m) } else { Err(errs) }
    }

    /// Pretty JSON with keys in struct order and a final newline (deterministic, architecture §3).
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn axis(&self, name: &str) -> Option<&Axis> {
        self.axes.iter().find(|a| a.name() == name)
    }

    /// Every problem, with pointers below `base` (empty for a machine file, `/machine/inline`
    /// inside a job).
    pub fn validate(&self, base: &str) -> Vec<DataError> {
        let mut e = Vec::new();
        let invalid = |p: String, m: String| DataError::at(code::INVALID_VALUE, p, m);
        if self.schema != MACHINE_SCHEMA {
            e.push(DataError::at(
                code::SCHEMA_VERSION,
                ptr(base, "schema"),
                format!("expected `{MACHINE_SCHEMA}`, found `{}`", self.schema),
            ));
        }
        if let Err(m) = check_id(&self.id) {
            e.push(invalid(ptr(base, "id"), m));
        }

        let mut names = BTreeSet::new();
        for (i, axis) in self.axes.iter().enumerate() {
            let at = ptr(&ptr(base, "axes"), i);
            let name = axis.name();
            if !names.insert(name) {
                e.push(DataError::at(
                    code::DUPLICATE_ID,
                    ptr(&at, "name"),
                    format!("axis {name} is defined twice"),
                ));
            }
            let (letters, dir, max_feed, max_accel) = match axis {
                Axis::Linear {
                    dir,
                    min,
                    max,
                    max_feed,
                    max_accel,
                    ..
                } => {
                    if min >= max {
                        e.push(invalid(
                            ptr(&at, "max"),
                            format!("{max} is not above min {min}"),
                        ));
                    }
                    (["X", "Y", "Z"], dir, max_feed, max_accel)
                }
                Axis::Rotary {
                    dir,
                    range,
                    max_feed,
                    max_accel,
                    body,
                    ..
                } => {
                    // D44: the unit's body, a box in machine coordinates.
                    if let Some(crate::job::FixtureShape::Box { min, max }) = body
                        && !(min.iter().chain(max).all(|v| v.is_finite())
                            && (0..3).all(|k| min[k] < max[k]))
                    {
                        e.push(invalid(
                            ptr(&ptr(&ptr(&at, "body"), "box"), "max"),
                            format!("{max:?} is not finite and above min {min:?} on every axis"),
                        ));
                    }
                    if let RotaryRange::Limited { min, max } = range
                        && min >= max
                    {
                        e.push(invalid(
                            ptr(&at, "range"),
                            format!("max {max} is not above min {min}"),
                        ));
                    }
                    (["A", "B", "C"], dir, max_feed, max_accel)
                }
            };
            if !letters.contains(&name) {
                e.push(invalid(
                    ptr(&at, "name"),
                    format!("`{name}` is not one of {letters:?}"),
                ));
            }
            let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
            if (len2 - 1.0).abs() > 1e-9 {
                e.push(invalid(
                    ptr(&at, "dir"),
                    format!("{dir:?} is not a unit vector"),
                ));
            }
            for (field, v) in [("max_feed", max_feed), ("max_accel", max_accel)] {
                if *v <= 0.0 {
                    e.push(invalid(ptr(&at, field), format!("must be above 0, is {v}")));
                }
            }
        }
        for letter in ["X", "Y", "Z"] {
            if !names.contains(letter) {
                e.push(invalid(
                    ptr(base, "axes"),
                    format!("no linear axis {letter}"),
                ));
            }
        }

        // The chain names every axis once; rotaries say which side they are on.
        let k = ptr(base, "kinematics");
        let mut listed = BTreeSet::new();
        for (side, list) in [
            ("part_side", &self.kinematics.part_side),
            ("tool_side", &self.kinematics.tool_side),
        ] {
            for (i, name) in list.iter().enumerate() {
                let at = ptr(&ptr(&k, side), i);
                match self.axis(name) {
                    None => e.push(DataError::at(code::UNKNOWN_REFERENCE, at, format!("no axis named `{name}`"))),
                    Some(Axis::Linear { .. }) if side == "part_side" => e.push(invalid(
                        at,
                        format!("linear axis {name} belongs on the tool side (G-code convention, architecture §5.1)"),
                    )),
                    Some(_) if !listed.insert(name.as_str()) => {
                        e.push(DataError::at(code::DUPLICATE_ID, at, format!("axis {name} is listed twice")))
                    }
                    Some(_) => {}
                }
            }
        }
        for name in &names {
            if !listed.contains(name) {
                e.push(invalid(
                    k.clone(),
                    format!("axis {name} is not in the kinematic chain"),
                ));
            }
        }

        let f = ptr(base, "feeds");
        for (field, v) in [
            ("max_cut", self.feeds.max_cut),
            ("max_plunge", self.feeds.max_plunge),
            ("rapid_estimate", self.feeds.rapid_estimate),
        ] {
            if v <= 0.0 {
                e.push(invalid(ptr(&f, field), format!("must be above 0, is {v}")));
            }
        }
        let s = ptr(base, "spindle");
        if !(self.spindle.min_rpm >= 0.0
            && self.spindle.min_rpm <= self.spindle.max_rpm
            && self.spindle.max_rpm > 0.0)
        {
            e.push(invalid(
                ptr(&s, "max_rpm"),
                format!(
                    "need 0 <= min_rpm <= max_rpm and max_rpm > 0, have {} and {}",
                    self.spindle.min_rpm, self.spindle.max_rpm
                ),
            ));
        }
        if self.spindle.directions.is_empty() {
            e.push(invalid(
                ptr(&s, "directions"),
                "at least one direction".to_owned(),
            ));
        }
        if self.spindle.spinup_s < 0.0 {
            e.push(invalid(
                ptr(&s, "spinup_s"),
                format!("must not be negative, is {}", self.spindle.spinup_s),
            ));
        }
        if let Some(laser) = &self.laser {
            let l = ptr(base, "laser");
            if !(laser.s_full.is_finite() && laser.s_full > 0.0) {
                e.push(invalid(
                    ptr(&l, "s_full"),
                    format!(
                        "must be a finite number above 0 (the S value of full power), is {}",
                        laser.s_full
                    ),
                ));
            }
            if let Err(p) = pathcraft_tool::check_power_range(laser.power_min, laser.power_max) {
                e.push(invalid(ptr(&l, &p.field), p.message));
            }
        }
        if self.controller.dialect.is_empty() {
            e.push(invalid(
                ptr(&ptr(base, "controller"), "dialect"),
                "empty".to_owned(),
            ));
        }
        if let Some(t) = self.controller.arc_tolerance_mm
            && !(t.is_finite() && t > 0.0)
        {
            e.push(invalid(
                ptr(&ptr(base, "controller"), "arc_tolerance_mm"),
                format!("must be a finite number above 0 (mm), is {t}"),
            ));
        }
        e
    }
}

impl Machine {
    /// The kinematic chain in WCS terms (architecture §5.1). `wcs_origin` is the WCS origin in
    /// machine coordinates (from `wcs_hint` or a measurement): it turns rotary pivots and linear
    /// travel limits into WCS terms. Without it, linear limits are unknown (the oracle then checks
    /// only the span, §5), and a machine with rotary axes is an error. Angles become radians.
    pub fn chain(&self, wcs_origin: Option<[f64; 3]>) -> Result<pathcraft_kin::Chain, DataError> {
        self.chain_with(wcs_origin, None)
    }

    /// The kinematic chain of a setup held by `workholding` (architecture §12.1). For rotary
    /// workholding the WCS origin lies on its joint's axis (D63), so that joint's pivot is the
    /// origin in WCS terms and needs no `wcs_hint`; every other axis is placed as [`Self::chain`]
    /// places it from `wcs_origin`. For table workholding it is [`Self::chain`].
    pub fn setup_chain(
        &self,
        workholding: &crate::job::Workholding,
        wcs_origin: Option<[f64; 3]>,
    ) -> Result<pathcraft_kin::Chain, DataError> {
        match workholding {
            crate::job::Workholding::Table => self.chain(wcs_origin),
            crate::job::Workholding::Rotary { joint, .. } => {
                self.chain_with(wcs_origin, Some(joint.as_str()))
            }
        }
    }

    /// [`Self::chain`], with rotary joint `on_axis` (if any) turning about the WCS origin.
    fn chain_with(
        &self,
        wcs_origin: Option<[f64; 3]>,
        on_axis: Option<&str>,
    ) -> Result<pathcraft_kin::Chain, DataError> {
        use pathcraft_geom::UnitVec3;
        use pathcraft_geom::Vec3;
        use pathcraft_kin::JointKind;
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let origin = wcs_origin.map(v);
        let mut joints = Vec::with_capacity(self.axes.len());
        for (i, axis) in self.axes.iter().enumerate() {
            let at = ptr(&ptr("/axes", i), "dir");
            let (dir, kind, max_feed, max_accel) = match axis {
                Axis::Linear {
                    dir,
                    min,
                    max,
                    max_feed,
                    max_accel,
                    ..
                } => {
                    let shift = origin.map(|o| o.dot(v(*dir)));
                    (
                        dir,
                        JointKind::Linear {
                            limits: shift.map(|s| (min - s, max - s)),
                        },
                        max_feed,
                        max_accel,
                    )
                }
                Axis::Rotary {
                    name,
                    dir,
                    pivot,
                    range,
                    max_feed,
                    max_accel,
                    ..
                } => {
                    let pivot = if on_axis == Some(name.as_str()) {
                        Vec3::ZERO
                    } else {
                        let Some(o) = origin else {
                            return Err(DataError::at(
                                code::INVALID_VALUE,
                                "/wcs_hint",
                                format!(
                                    "rotary axis {name} needs the WCS origin in machine coordinates (wcs_hint) to place its pivot"
                                ),
                            ));
                        };
                        v(*pivot) - o
                    };
                    let range = match range {
                        RotaryRange::Continuous(_) => pathcraft_kin::Range::Continuous,
                        RotaryRange::Limited { min, max } => pathcraft_kin::Range::Limited {
                            min: pathcraft_geom::m::deg_to_rad(*min),
                            max: pathcraft_geom::m::deg_to_rad(*max),
                        },
                    };
                    (dir, JointKind::Rotary { pivot, range }, max_feed, max_accel)
                }
            };
            let dir = UnitVec3::new(v(*dir))
                .ok_or_else(|| DataError::at(code::INVALID_VALUE, at, "not a direction"))?;
            joints.push(pathcraft_kin::Joint {
                name: axis.name().to_owned(),
                dir,
                kind,
                max_feed: *max_feed,
                max_accel: *max_accel,
            });
        }
        fn names(l: &[String]) -> Vec<&str> {
            l.iter().map(String::as_str).collect()
        }
        pathcraft_kin::Chain::new(
            joints,
            &names(&self.kinematics.part_side),
            &names(&self.kinematics.tool_side),
        )
        .map_err(|e| DataError::at(code::INVALID_VALUE, "/kinematics", e.to_string()))
    }
}

/// Ids: 1 to 64 characters of ASCII letters, digits, `-`, `_` and `.`.
pub fn check_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not an id (1 to 64 of A-Z a-z 0-9 - _ .)"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const ROUTER: &str = r#"{
  "schema": "pathcraft.machine/1",
  "id": "generic-grbl-300x300",
  "name": "Generic GRBL router 300x300",
  "axes": [
    { "kind": "linear", "name": "X", "dir": [1, 0, 0], "min": 0, "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "kind": "linear", "name": "Y", "dir": [0, 1, 0], "min": 0, "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "kind": "linear", "name": "Z", "dir": [0, 0, 1], "min": -80, "max": 0, "max_feed": 1000, "max_accel": 200 }
  ],
  "kinematics": { "part_side": [], "tool_side": ["X", "Y", "Z"] },
  "feeds": { "max_cut": 4000, "max_plunge": 800, "rapid_estimate": 5000 },
  "spindle": { "control": "pwm", "min_rpm": 8000, "max_rpm": 24000, "directions": ["cw"], "spinup_s": 3.0 },
  "tool_change": { "type": "manual", "procedure": "split_files" },
  "controller": { "dialect": "grbl-1.1", "overrides": {} },
  "wcs_hint": { "G54": [150, 150, -40] }
}"#;

    fn with(edit: impl Fn(&mut serde_json::Value)) -> String {
        let mut v: serde_json::Value = serde_json::from_str(ROUTER).unwrap();
        edit(&mut v);
        v.to_string()
    }

    fn codes(text: &str) -> Vec<(&'static str, String)> {
        match Machine::from_json(text) {
            Ok(_) => vec![],
            Err(es) => es
                .into_iter()
                .map(|e| (e.code, e.location.to_string()))
                .collect(),
        }
    }

    #[test]
    fn the_architecture_example_parses_and_round_trips() {
        let m = Machine::from_json(ROUTER).unwrap();
        assert_eq!(m.axes.len(), 3);
        assert_eq!(
            m.wcs_hint.get(&WcsRegister::G54),
            Some(&[150.0, 150.0, -40.0])
        );
        let again = Machine::from_json(&m.to_json()).unwrap();
        assert_eq!(again, m);
        assert_eq!(again.to_json(), m.to_json());
    }

    #[test]
    fn a_fourth_axis_is_read_and_validated() {
        let text = with(|v| {
            v["axes"].as_array_mut().unwrap().push(serde_json::json!({
                "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
                "range": "continuous", "max_feed": 7200, "max_accel": 3600
            }));
            v["kinematics"]["part_side"] = serde_json::json!(["A"]);
        });
        let m = Machine::from_json(&text).unwrap();
        assert!(matches!(
            m.axis("A"),
            Some(Axis::Rotary {
                range: RotaryRange::Continuous(_),
                ..
            })
        ));
        let limited = text.replace("\"continuous\"", "{\"min\": -90, \"max\": 90}");
        let m = Machine::from_json(&limited).unwrap();
        assert!(matches!(
            m.axis("A"),
            Some(Axis::Rotary {
                range: RotaryRange::Limited { .. },
                ..
            })
        ));
    }

    #[test]
    fn unknown_fields_and_versions_are_errors() {
        assert_eq!(codes(&with(|v| v["colour"] = "red".into()))[0].0, "parse");
        assert_eq!(
            codes(&with(|v| v["schema"] = "pathcraft.machine/2".into())),
            vec![("schema_version", "/schema".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| {
                v.as_object_mut().unwrap().remove("schema");
            })),
            vec![("schema_version", "/schema".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["axes"][0]["speed"] = 1.into()))[0].0,
            "parse"
        );
        assert_eq!(codes("{ not json")[0].0, "parse");
    }

    #[test]
    fn validation_errors_carry_pointers() {
        assert_eq!(
            codes(&with(|v| v["axes"][0]["dir"] = serde_json::json!([1, 1, 0]))),
            vec![("invalid_value", "/axes/0/dir".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["axes"][2]["min"] = 5.into())),
            vec![("invalid_value", "/axes/2/max".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["axes"][1]["name"] = "Q".into())),
            vec![
                ("invalid_value", "/axes/1/name".to_owned()),
                ("invalid_value", "/axes".to_owned()),
                ("unknown_reference", "/kinematics/tool_side/1".to_owned()),
                ("invalid_value", "/kinematics".to_owned()),
            ]
        );
        assert_eq!(
            codes(&with(
                |v| v["kinematics"]["part_side"] = serde_json::json!(["X"])
            )),
            vec![("invalid_value", "/kinematics/part_side/0".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["feeds"]["max_cut"] = 0.into())),
            vec![("invalid_value", "/feeds/max_cut".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["id"] = "has space".into())),
            vec![("invalid_value", "/id".to_owned())]
        );
        assert_eq!(
            codes(&with(|v| v["controller"]["overrides"]["feed"] = 1.into()))[0].0,
            "parse"
        );
    }

    /// `controller.arc_tolerance_mm` (D94) is optional; a stated value is a length above 0.
    #[test]
    fn the_arc_tolerance_is_optional_and_above_zero() {
        let m = Machine::from_json(ROUTER).unwrap();
        assert_eq!(m.controller.arc_tolerance_mm, None);
        assert!(!m.to_json().contains("arc_tolerance_mm"));
        let stated = with(|v| v["controller"]["arc_tolerance_mm"] = 0.002.into());
        let m = Machine::from_json(&stated).unwrap();
        assert_eq!(m.controller.arc_tolerance_mm, Some(0.002));
        let again = Machine::from_json(&m.to_json()).unwrap();
        assert_eq!(again, m);
        for bad in [0.0, -0.002] {
            assert_eq!(
                codes(&with(|v| v["controller"]["arc_tolerance_mm"] = bad.into())),
                vec![("invalid_value", "/controller/arc_tolerance_mm".to_owned())],
                "{bad}"
            );
        }
        // A number JSON cannot hold as a finite one is no tolerance either.
        let huge = stated.replace("0.002", "1e999");
        assert!(Machine::from_json(&huge).is_err());
        assert_eq!(
            codes(&with(
                |v| v["controller"]["arc_tolerance_mm"] = "fine".into()
            ))[0]
                .0,
            "parse"
        );
        // NaN and infinity cannot come from JSON, but a `Machine` built in code is checked too.
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            let mut m = Machine::from_json(ROUTER).unwrap();
            m.controller.arc_tolerance_mm = Some(bad);
            assert!(
                m.validate("").iter().any(|e| e.code == "invalid_value"),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_chain_is_in_wcs_terms() {
        let m = Machine::from_json(ROUTER).unwrap();
        let c = m.chain(Some([150.0, 150.0, -40.0])).unwrap();
        assert!(!c.has_rotary());
        let x = &c.joints()[0];
        assert_eq!(
            x.kind,
            pathcraft_kin::JointKind::Linear {
                limits: Some((-150.0, 150.0))
            }
        );
        let z = &c.joints()[2];
        assert_eq!(
            z.kind,
            pathcraft_kin::JointKind::Linear {
                limits: Some((-40.0, 40.0))
            }
        );
        let c = m.chain(None).unwrap();
        assert_eq!(
            c.joints()[0].kind,
            pathcraft_kin::JointKind::Linear { limits: None }
        );
    }

    #[test]
    fn a_rotary_chain_needs_the_wcs_origin() {
        let text = with(|v| {
            v["axes"].as_array_mut().unwrap().push(serde_json::json!({
                "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
                "range": { "min": -90, "max": 90 }, "max_feed": 7200, "max_accel": 3600
            }));
            v["kinematics"]["part_side"] = serde_json::json!(["A"]);
        });
        let m = Machine::from_json(&text).unwrap();
        assert_eq!(m.chain(None).unwrap_err().location.to_string(), "/wcs_hint");
        let c = m.chain(Some([150.0, 150.0, -40.0])).unwrap();
        let a = &c.joints()[3];
        assert!(matches!(
            a.kind,
            pathcraft_kin::JointKind::Rotary { pivot, range: pathcraft_kin::Range::Limited { min, .. } }
                if pivot == pathcraft_geom::Vec3::new(-150.0, 0.0, 0.0) && (min + std::f64::consts::FRAC_PI_2).abs() < 1e-15
        ));
    }

    #[test]
    fn huge_numbers_and_files_are_errors() {
        assert_eq!(codes(&with(|v| v["feeds"]["max_cut"] = 1.into())).len(), 0);
        let text = ROUTER.replace("\"max_cut\": 4000", "\"max_cut\": 1e999");
        assert_eq!(codes(&text)[0].0, "parse");
        let big = " ".repeat(crate::error::MAX_FILE_BYTES + 1);
        assert_eq!(codes(&big)[0].0, "too_large");
    }
}
