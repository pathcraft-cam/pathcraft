//! The tool axes that turn while they cut (architecture §12.1, "Wrapped 2.5D" and
//! "`Simultaneous`", D69; roadmap M7.5): `wrapped` with its joint and optional `radius`,
//! `simultaneous` with its policy, and the rotary operation kinds that take it. Validated in
//! full, so that an M7 job reads and checks before its planning lands; planning still answers
//! `unsupported_axis_mode` (`pathcraft_strategy::fixed_axis`).
//!
//! The rules: both need the setup's rotary workholding, and a wrapped drawing lies about the
//! setup's own joint; the wrap radius is `radius`, else the stock cylinder's, which must then
//! lie on the joint's axis (within `rotary::ON_AXIS_TOL`, D63's bound for an origin on the
//! axis). `wrapped` is for the 2D kinds ([`OpKind::wraps`]); `simultaneous` is for the rotary
//! kinds and they take nothing else ([`OpKind::turns_simultaneously`]); rotary roughing starts
//! from cylinder stock. A pairing this build has no plan for is `unsupported_axis_mode`, a
//! wrong value `invalid_value`, each at its JSON pointer.

use super::Errors;
use crate::error::code;
use crate::error::ptr;
use crate::job::*;
use crate::machine::Machine;
use crate::rotary::ON_AXIS_TOL;
use crate::rotary::cylinder_off_axis;

impl Job {
    /// `min_core`: a finite radius above 0 on an operation that reads it, an ignored field
    /// on any other (D165: never a value that reads as if it took effect).
    fn check_min_core(&self, e: &mut Errors, at: &str, op: &Operation) {
        let Some(core) = op.min_core else {
            return;
        };
        let pointer = ptr(at, "min_core");
        if !op.reads_min_core() {
            e.push(
                code::IGNORED_FIELD,
                pointer,
                format!(
                    "`min_core` is the core a wrapped profile, pocket or engraving and \
                     rotary_rough and rotary_finish keep around the rotary axis; this `{}` \
                     does not read it: remove it",
                    op.kind.name()
                ),
            );
        } else if !(core.is_finite() && core > 0.0) {
            e.invalid(
                pointer,
                format!("must be a finite distance above 0 (mm), is {core}"),
            );
        }
    }

    pub(super) fn check_turning(
        &self,
        e: &mut Errors,
        at: &str,
        s: &Setup,
        op: &Operation,
        machine: Option<&Machine>,
    ) {
        let axis = ptr(at, "tool_axis");
        let kind = op.kind.name();
        if matches!(op.kind, OpKind::RotaryRough(_))
            && !matches!(s.stock.shape, StockShape::Cylinder { .. })
        {
            e.invalid(
                ptr(&ptr(at, "kind"), "rotary_rough"),
                "rotary roughing cuts radial levels down from cylinder stock: give the setup \
                 `stock.shape.cylinder`",
            );
        }
        self.check_min_core(e, at, op);
        let rotary_joint = match &s.workholding {
            Workholding::Rotary { joint, .. } => Some(joint.as_str()),
            Workholding::Table => None,
        };
        match &op.tool_axis {
            ToolAxis::Wrapped { joint, radius } => {
                let wa = ptr(&axis, "wrapped");
                // The kind first: a facing wrapped on a table setup is one problem, said once.
                if !op.kind.wraps() {
                    e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        wa.clone(),
                        format!(
                            "`{kind}` is not wrapped onto a cylinder; profile, pocket, drill, \
                             engrave, laser_line and laser_fill are"
                        ),
                    );
                }
                if let Some(r) = radius
                    && !(r.is_finite() && *r > 0.0)
                {
                    e.invalid(
                        ptr(&wa, "radius"),
                        format!("must be a finite radius above 0 (mm), is {r}"),
                    );
                }
                let Some(own) = rotary_joint else {
                    if op.kind.wraps() {
                        e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        wa,
                        "a wrapped drawing lies on a cylinder about the setup's rotary axis: it \
                         needs rotary workholding (`workholding.rotary`); a table setup \
                         machines with +Z only",
                        );
                    }
                    return;
                };
                let ja = ptr(&wa, "joint");
                if joint.is_empty() {
                    e.invalid(
                        ja,
                        format!("names no joint; give the setup's rotary joint `{own}`"),
                    );
                } else if joint != own {
                    match machine {
                        Some(m) if m.axis(joint).is_none() => e.push(
                            code::UNKNOWN_REFERENCE,
                            ja,
                            format!(
                                "the machine has no axis {joint}; the drawing wraps about the \
                                 setup's rotary joint `{own}`"
                            ),
                        ),
                        _ => e.push(
                            code::UNSUPPORTED_AXIS_MODE,
                            ja,
                            format!(
                                "only the setup's rotary joint `{own}` is wrapped about in this \
                                 build: `{joint}` is not it"
                            ),
                        ),
                    }
                }
                if radius.is_some() {
                    return;
                }
                if !matches!(s.stock.shape, StockShape::Cylinder { .. }) {
                    e.invalid(
                        wa,
                        format!(
                            "gives no `radius`, and the setup's stock is no cylinder to take the \
                             wrap radius from: give `radius` (mm), or cylinder stock on the axis \
                             of `{own}`"
                        ),
                    );
                    return;
                }
                // The machine's absence, or a joint that is not its rotary axis, is reported
                // where the setup names it (`check_rotary`).
                if let Some(off) = machine.and_then(|m| cylinder_off_axis(s, m))
                    && off > ON_AXIS_TOL
                {
                    e.invalid(
                        wa,
                        format!(
                            "gives no `radius`, and the stock cylinder lies off the axis of \
                             `{own}` (an end of its axis is {off:.3} mm from it), so its radius \
                             is no radius about that axis: give `radius` (mm), or put the stock \
                             on the axis"
                        ),
                    );
                }
            }
            ToolAxis::Simultaneous { policy } => {
                let sa = ptr(&axis, "simultaneous");
                if SimultaneousPolicy::parse(policy).is_none() {
                    let names: Vec<&str> =
                        SimultaneousPolicy::ALL.iter().map(|p| p.name()).collect();
                    e.invalid(
                        ptr(&sa, "policy"),
                        format!(
                            "no policy `{policy}`; the policies are: {}",
                            names.join(", ")
                        ),
                    );
                }
                if !op.kind.turns_simultaneously() {
                    e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        sa.clone(),
                        format!(
                            "`{kind}` plans with a fixed, indexed or wrapped tool axis; a \
                             simultaneous one is for rotary_rough and rotary_finish"
                        ),
                    );
                }
                if rotary_joint.is_none() && op.kind.turns_simultaneously() {
                    e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        sa,
                        "a simultaneous tool axis turns the part on the setup's rotary axis: it \
                         needs rotary workholding (`workholding.rotary`); a table setup \
                         machines with +Z only",
                    );
                }
            }
            ToolAxis::Fixed(_) | ToolAxis::Indexed { .. } => {
                if op.kind.turns_simultaneously() {
                    e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        axis.clone(),
                        format!(
                            "`{kind}` turns the part under a radial tool: give `tool_axis: \
                             {{\"simultaneous\": {{\"policy\": \"radial\"}}}}`"
                        ),
                    );
                }
            }
        }
    }
}
