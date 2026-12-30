//! Rotary setups in the desktop UI (M6.16, architecture §12.1): what the editors need to know
//! of the job's machine's rotary axes, and how the setup and operation editors follow them.
//!
//! - **Setup editor.** *On a rotary axis* offers the machine's rotary joints that turn the part
//!   (`machine.list`'s `part_side`, or the inline machine's `kinematics.part_side`) as a choice;
//!   a machine without one keeps the free-text joint, which the validator then marks. A
//!   removable rotary unit (D44) adds *Rotary unit mounted* (`rotary_mounted`, on when absent).
//!   Choosing *On a rotary axis* while the clearance is the plane with derived heights switches
//!   it to the cylinder with derived radii, and *On the table* switches a cylinder with derived
//!   radii back to the plane ([`follow_workholding`]): the validator allows no other pairing, and
//!   values the user typed are never replaced.
//! - **Operation editor.** On a rotary setup an operation's *Tool axis* is a choice
//!   ([`axis_field`], M7.17): its index angle ([`index_deg`], `tool_axis.indexed.joints[<joint>]`),
//!   a number field in degrees, where a new operation starts at 0° ([`indexed_axis`]); a
//!   drawing wrapped onto a cylinder about the setup's joint, its radius left to the stock's
//!   until typed; or the axis turning as it cuts (`simultaneous`, `radial`). The joint and the
//!   policy, which a turning axis cannot be without, are filled in once it is chosen
//!   ([`follow_tool_axis`]). Which kinds take which axis is the job validator's: a pairing it
//!   refuses is marked beside the field with its message and nothing is sent, the choice never
//!   narrowed. A tool axis the field does not edit (a tilted fixed axis, several joints) is
//!   shown in words and kept as it is, never turned into an index angle or read as +Z (rule 7,
//!   [`axis_editable`]).
//! - **3D view.** The shell asks `view.scene` for the selected operation's frame on a rotary
//!   setup (`op`), so the part, the stock and the toolpath stand as they do at its index angle,
//!   and draws the rotary axis and the clearance cylinder (`crate::view3d`).
//! - **Picking faces.** On a rotary setup faces are read in the operation's frame at its index
//!   angle, so *Select geometry* picks them only while the 3D view shows that operation, up to
//!   date, at the angle the job has (`Shell::rotary_pick_why_not`): an angle or an axis typed
//!   and not applied, a new operation (not in the job yet), a view still loading, or a tool
//!   axis that turns as it cuts (no one angle) is refused with the reason.
//!
//! Every edit goes through the editors' one `job.edit` or `op.update` (architecture §9.1).

use crate::form::Form;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

/// A rotary joint of the machine that turns the part.
#[derive(Debug, Clone, PartialEq)]
pub struct RotaryJoint {
    /// Its letter (A, B, C).
    pub name: String,
    /// Its range in degrees; `None` when it turns without limit or the machine does not say.
    pub range_deg: Option<[f64; 2]>,
    /// It turns without limit (the job validator still caps an index angle, and marks one
    /// past its cap beside the field).
    pub continuous: bool,
}

/// The rotary axes of the job's machine that a setup can hold its part on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RotaryAxes {
    /// The part-side rotary joints, in the machine's order.
    pub joints: Vec<RotaryJoint>,
    /// Whether a rotary axis is a removable unit (D44): setups say whether it is mounted.
    pub removable: bool,
}

impl RotaryAxes {
    /// From a `machine.list` entry (`axes[]` with `kind`, `part_side`, `range_deg`,
    /// `removable`).
    pub fn of_summary(m: &Value) -> RotaryAxes {
        let mut out = RotaryAxes::default();
        for a in m["axes"].as_array().into_iter().flatten() {
            if a["kind"] != "rotary" {
                continue;
            }
            out.removable |= a["removable"].as_bool().unwrap_or(false);
            if a["part_side"].as_bool().unwrap_or(false)
                && let Some(name) = a["name"].as_str()
            {
                out.joints.push(RotaryJoint {
                    name: name.to_owned(),
                    range_deg: pair(&a["range_deg"]),
                    continuous: a["continuous"].as_bool().unwrap_or(false),
                });
            }
        }
        out
    }

    /// From a machine file's value (an inline machine: `axes[]` with `kind`, `range`,
    /// `removable`, and `kinematics.part_side`).
    pub fn of_machine_file(m: &Value) -> RotaryAxes {
        let part_side: Vec<&str> = m["kinematics"]["part_side"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut out = RotaryAxes::default();
        for a in m["axes"].as_array().into_iter().flatten() {
            if a["kind"] != "rotary" {
                continue;
            }
            out.removable |= a["removable"].as_bool().unwrap_or(false);
            if let Some(name) = a["name"].as_str()
                && part_side.contains(&name)
            {
                let r = &a["range"];
                out.joints.push(RotaryJoint {
                    name: name.to_owned(),
                    range_deg: r["min"]
                        .as_f64()
                        .zip(r["max"].as_f64())
                        .map(|(lo, hi)| [lo, hi]),
                    continuous: r == "continuous",
                });
            }
        }
        out
    }

    /// The joint called `name`.
    pub fn joint(&self, name: &str) -> Option<&RotaryJoint> {
        self.joints.iter().find(|j| j.name == name)
    }

    /// The joints' names, for the setup editor's choice.
    pub fn names(&self) -> Vec<String> {
        self.joints.iter().map(|j| j.name.clone()).collect()
    }
}

fn pair(v: &Value) -> Option<[f64; 2]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
}

/// The joint a setup holds its part on (`workholding.rotary.joint`), `None` on the table.
pub fn setup_joint(setup: &Value) -> Option<&str> {
    setup["workholding"]["rotary"]["joint"].as_str()
}

/// An operation's index angle on joint `joint` (`tool_axis.indexed.joints[joint]`), degrees;
/// `None` when its tool axis is not indexed on that joint.
pub fn index_deg(op: &Value, joint: &str) -> Option<f64> {
    op["tool_axis"]["indexed"]["joints"][joint].as_f64()
}

/// Whether an operation's tool axis is one the index-angle field edits: indexed on `joint`
/// alone, or absent or the fixed +Z (which on a rotary setup stand at 0°). Anything else is
/// kept as it is (rule 7).
pub fn index_editable(op: &Value, joint: &str) -> bool {
    let axis = &op["tool_axis"];
    if axis.is_null() {
        return true;
    }
    if let Some(j) = axis["indexed"]["joints"].as_object() {
        return j.len() == 1 && j.contains_key(joint);
    }
    let z = axis["fixed"]
        .as_array()
        .and_then(|a| <[Value; 3]>::try_from(a.clone()).ok())
        .map(|[x, y, z]| [x.as_f64(), y.as_f64(), z.as_f64()]);
    z == Some([Some(0.0), Some(0.0), Some(1.0)])
}

/// The tool axis of an operation at `deg` degrees on `joint`.
pub fn indexed_axis(joint: &str, deg: f64) -> Value {
    json!({ "indexed": { "joints": { joint: deg } } })
}

/// The form keys of the setup editor's workholding and clearance choices and of the fields
/// whose values make a clearance the user's own.
const WORKHOLDING: &str = "/workholding#";
const CLEARANCE: &str = "/clearance#";
const PLANE_FIELDS: [&str; 2] = ["/clearance/plane/safe_z", "/clearance/plane/clearance_z"];
const CYLINDER_FIELDS: [&str; 2] = [
    "/clearance/cylinder/safe_r",
    "/clearance/cylinder/clearance_r",
];

/// Keeps a setup form's clearance in step with its workholding: rotary workholding with the
/// plane of derived heights gets the cylinder of derived radii, table workholding with the
/// derived cylinder the plane. A clearance with a value the user typed stays as it is (the
/// validator marks the pairing then). Returns whether it changed the form.
pub(crate) fn follow_workholding(form: &mut Form) -> bool {
    let empty = |form: &Form, keys: &[&str]| {
        keys.iter()
            .all(|k| form.values.get(*k).is_none_or(|v| v.trim().is_empty()))
    };
    let (Some(w), Some(c)) = (
        form.values.get(WORKHOLDING).cloned(),
        form.values.get(CLEARANCE).cloned(),
    ) else {
        return false;
    };
    let to = match (w.as_str(), c.as_str()) {
        ("rotary", "plane") if empty(form, &PLANE_FIELDS) => "cylinder",
        ("table", "cylinder") if empty(form, &CYLINDER_FIELDS) => "plane",
        _ => return false,
    };
    form.values.insert(CLEARANCE.to_owned(), to.to_owned());
    true
}

/// The form keys of the operation editor's tool-axis choice and the values a turning axis
/// cannot be without.
const AXIS: &str = "/tool_axis#";
const WRAPPED_JOINT: &str = "/tool_axis/wrapped/joint";
const POLICY: &str = "/tool_axis/simultaneous/policy";

/// Fills what an operation form's tool axis cannot be without, once it is chosen (M7.17): a
/// wrapped axis's joint is the setup's, `joint` (the job needs it on the setup's rotary
/// workholding), and a simultaneous axis's policy the only one, `radial`, while they are
/// empty. A value the user chose stays as it is. Returns whether it changed the form.
pub(crate) fn follow_tool_axis(form: &mut Form, joint: &str) -> bool {
    let fill = match form.values.get(AXIS).map(String::as_str) {
        Some("wrapped") => (WRAPPED_JOINT, joint),
        Some("simultaneous") => (POLICY, "radial"),
        _ => return false,
    };
    if form
        .values
        .get(fill.0)
        .is_some_and(|v| !v.trim().is_empty())
    {
        return false;
    }
    form.values.insert(fill.0.to_owned(), fill.1.to_owned());
    true
}

impl crate::Shell {
    /// The rotary axes of the open job's machine: the library's entry for a reference, the
    /// machine itself when inline; none without a job or for a machine the library lacks.
    pub(crate) fn rotary_axes(&self) -> RotaryAxes {
        let Some(j) = self.ws.job.as_ref() else {
            return RotaryAxes::default();
        };
        let inline = &j.job["machine"]["inline"];
        if inline.is_object() {
            return RotaryAxes::of_machine_file(inline);
        }
        let Some(id) = j.machine_id() else {
            return RotaryAxes::default();
        };
        self.ws
            .machines
            .iter()
            .find(|m| m["id"] == id)
            .map(RotaryAxes::of_summary)
            .unwrap_or_default()
    }
}

/// The operation as the operation editor's form shows it on a setup held on `joint`: an absent
/// tool axis or the fixed +Z, which stand at 0° there, as the index angle 0, so the index-angle
/// field has its value. Any other tool axis is left as it is.
pub fn shown_op(op: &Value, joint: &str) -> Value {
    let mut out = op.clone();
    if index_editable(op, joint)
        && index_deg(op, joint).is_none()
        && let Some(m) = out.as_object_mut()
    {
        m.insert("tool_axis".to_owned(), indexed_axis(joint, 0.0));
    }
    out
}

/// The operation `new` built from [`shown_op`] of `old`, with `old`'s own tool axis back where
/// the index angle stayed 0 and `old` had none or the fixed +Z: an edit of another field does
/// not rewrite the tool axis.
pub fn keep_axis(old: &Value, new: &mut Value, joint: &str) {
    let untouched = index_deg(old, joint).is_none()
        && index_editable(old, joint)
        && index_deg(new, joint) == Some(0.0)
        && new["tool_axis"]["indexed"]["joints"]
            .as_object()
            .is_some_and(|j| j.len() == 1);
    if !untouched {
        return;
    }
    let Some(m) = new.as_object_mut() else {
        return;
    };
    match old.get("tool_axis") {
        Some(axis) => m.insert("tool_axis".to_owned(), axis.clone()),
        None => m.remove("tool_axis"),
    };
}

/// The operation editor's index-angle field for `joint` (M6.16).
pub(crate) fn index_field(joint: &RotaryJoint) -> crate::form::Field {
    let range = match (joint.range_deg, joint.continuous) {
        (Some([lo, hi]), _) => format!("from {}° to {}°", deg(lo), deg(hi)),
        (None, true) => {
            "any angle the job format takes (it turns without limit; the field marks an \
             angle past the format's cap)"
                .to_owned()
        }
        (None, false) => "the angles the machine gives it".to_owned(),
    };
    crate::form::Field::req(
        "Index angle (deg)",
        &format!("/joints/{}", escape(&joint.name)),
    )
    .hint(&format!(
        "The angle of {} the part is turned to for this operation",
        joint.name
    ))
    .tooltip(&format!(
        "The setup holds the part on rotary axis {}: the operation machines with the part \
         turned to this angle and the tool vertical, as if it were a setup of its own; the \
         part turns on the clearance cylinder between operations. {} takes {range}.",
        joint.name, joint.name
    ))
}

/// Whether an operation's tool axis is one the tool-axis field edits on a setup held on
/// `joint` (M7.17): one [`index_editable`] takes, or `wrapped`, or `simultaneous`. Anything
/// else (a tilted fixed axis, several joints) is kept as it is and shown in words (rule 7).
pub fn axis_editable(op: &Value, joint: &str) -> bool {
    let axis = &op["tool_axis"];
    index_editable(op, joint)
        || axis.get("wrapped").is_some_and(Value::is_object)
        || axis.get("simultaneous").is_some_and(Value::is_object)
}

/// The operation editor's tool-axis field on a setup held on `joint` (M6.16, M7.17): the
/// index angle, the drawing wrapped onto a cylinder about the joint, or the axis turning as it
/// cuts. Which kinds take which axis is the engine's to say: a pairing it refuses is marked
/// beside this field by its message (architecture §9.1), never left out of the choice.
pub(crate) fn axis_field(joint: &RotaryJoint) -> crate::form::Field {
    use crate::form::Absent;
    use crate::form::Field;
    use crate::form::Kind;
    use crate::form::Variant;
    let wrapped = vec![
        Field::new(
            "Rotary joint",
            "/joint",
            Kind::Choice(vec![joint.name.clone()]),
        )
        .hint("The rotary axis the drawing is wrapped around")
        .tooltip(&format!(
            "The setup holds the part on {}, so the drawing is wrapped around it.",
            joint.name
        )),
        Field::num("Wrap radius (mm)", "/radius")
            .default_text("the cylinder stock's radius")
            .hint("The radius of the cylinder the drawing is laid on")
            .tooltip(
                "The drawing's first coordinate runs along the axis, its second is the length \
                 round this cylinder; depths are measured from it, towards the axis. Default: \
                 the radius of the setup's cylinder stock, which must then lie on the axis.",
            ),
    ];
    let simultaneous = vec![
        Field::choice("Policy", "/policy", &["radial"])
            .hint("How the tool axis is chosen at each point")
            .tooltip(
                "Radial: the tool axis points at the rotary axis at every point, the part \
                 turning under the tool as it cuts.",
            ),
    ];
    Field::new(
        "Tool axis",
        "/tool_axis",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![
                Variant::with("indexed", vec![index_field(joint)]),
                Variant::with("wrapped", wrapped),
                Variant::with("simultaneous", simultaneous),
            ],
        },
    )
    .labels(&crate::labels::TOOL_AXIS)
    .hint("How the tool stands to the part while it cuts")
    .tooltip(&format!(
        "Indexed: the part is turned to one angle of {j} and the operation machines with the \
         tool vertical, as a setup of its own. Wrapped: a drawing is laid on a cylinder about \
         {j} and cut with the tool pointing at the axis, the part turning under it (profile, \
         pocket, drilling and engraving). Simultaneous: the tool axis turns as it cuts, \
         pointing at the axis (rotary roughing and finishing of a 3D part). A pairing the \
         program cannot make is marked here with the reason.",
        j = joint.name
    ))
}

/// `name` as one JSON Pointer token (RFC 6901: `~` as `~0`, `/` as `~1`).
fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// An angle in degrees as the UI writes it ("90", "-22.5"), without the degree sign.
pub fn deg(x: f64) -> String {
    crate::status_bar::mm(x)
}

impl crate::Shell {
    /// The operation whose frame the 3D view shows (M6.16): the selected operation, when it
    /// belongs to the active setup and that setup is held on a rotary axis. `None` otherwise:
    /// the view shows the setup's workpiece frame.
    pub(crate) fn scene_op(&self) -> Option<String> {
        let crate::workspace::Selection::Op(id) = &self.ws.selection else {
            return None;
        };
        let j = self.ws.job.as_ref()?;
        let (s, _) = j.find_op(id)?;
        let setup = j.setups().get(s)?;
        if setup["id"].as_str() != self.setup.as_deref() {
            return None;
        }
        setup_joint(setup)?;
        Some(id.clone())
    }
}

impl crate::Shell {
    /// Why faces or a solid's edges cannot be picked now for the operation of form `key` (`op:<id>`, `new-op`) on
    /// a setup held on a rotary axis (M6.16): they are read in the operation's frame at its
    /// index angle, so the 3D view must show that operation, loaded and up to date, at the angle
    /// the job has. `None` on the table, or when it does.
    pub(crate) fn rotary_pick_why_not(&self, key: &str) -> Option<String> {
        let j = self.ws.job.as_ref()?;
        let (s, id) = match key.strip_prefix("op:") {
            Some(id) => (j.find_op(id)?.0, Some(id)),
            None => (self.setup_index()?, None),
        };
        let joint = setup_joint(j.setups().get(s)?)?;
        let Some(id) = id else {
            return Some(
                "Add the operation first: on a rotary setup faces and edges are picked with the \
                 part turned to the operation's index angle, which the 3D view shows once the \
                 operation is in the job"
                    .to_owned(),
            );
        };
        let op = j.find_op(id).and_then(|(s, o)| j.ops(s).get(o));
        if op.is_some_and(|op| {
            op["tool_axis"].get("wrapped").is_some()
                || op["tool_axis"].get("simultaneous").is_some()
        }) {
            return Some(
                "The operation's tool axis turns as it cuts: faces and edges are picked with the \
                 part turned to one index angle, which a wrapped or simultaneous operation does \
                 not have"
                    .to_owned(),
            );
        }
        if let Some(form) = self.ws.forms.get(key) {
            let at = format!("/tool_axis/indexed/joints/{}", escape(joint));
            let typed = form.values.get(&at).map(|v| v.trim());
            let choice =
                |m: &BTreeMap<String, String>| m.get("/tool_axis#").map(|v| v.trim().to_owned());
            if typed != form.loaded.get(&at).map(|v| v.trim())
                || choice(&form.values) != choice(&form.loaded)
            {
                return Some(
                    "Apply the index angle first: the 3D view shows the part at the angle the \
                     job has, and the faces and edges are read there"
                        .to_owned(),
                );
            }
        }
        let shown = match self.view.state() {
            crate::view3d::ViewState::Ready(l) => l.operation.as_deref() == Some(id),
            _ => false,
        };
        if !shown || self.view_stale || self.busy() || self.view_op.as_deref() != Some(id) {
            return Some(format!(
                "The 3D view does not show {id} at its index angle yet: wait until it has loaded"
            ));
        }
        None
    }
}
