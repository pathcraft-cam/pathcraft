//! Which head an operation works with, a spindle or a laser, and the check that its `tool`
//! names that kind (architecture §3, "Tool").
//!
//! A job lists cutting tools (`tools`) and laser heads (`lasers`) in one id space, and an
//! operation's `tool` names either. Every operation kind works with one head
//! ([`OpKind::head`]); an operation given the other kind is `unsupported` at its `tool`, never
//! planned with a stand-in (AGENTS.md rule 2). [`Job::validate`] runs the check for every
//! operation, and [`head_problem`] is the one wording of it.

use crate::job::Job;
use crate::job::LaserEntry;
use crate::job::OpKind;
use crate::job::Operation;
use crate::job::ToolEntry;

/// What an operation works with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    /// A rotating cutter: a tool of the job's `tools`.
    Spindle,
    /// A beam: a laser of the job's `lasers`.
    Laser,
}

impl Head {
    /// The operation in words: "spindle operation", "laser operation".
    pub fn operation_name(self) -> &'static str {
        match self {
            Head::Spindle => "spindle operation",
            Head::Laser => "laser operation",
        }
    }

    /// The tool in words: "cutting tool", "laser".
    pub fn tool_name(self) -> &'static str {
        match self {
            Head::Spindle => "cutting tool",
            Head::Laser => "laser",
        }
    }
}

impl OpKind {
    /// The head the kind works with. Every kind is listed, so a new one has to say.
    pub fn head(&self) -> Head {
        match self {
            OpKind::Facing(_)
            | OpKind::Profile(_)
            | OpKind::Pocket(_)
            | OpKind::Drill(_)
            | OpKind::Dropcutter(_)
            | OpKind::Waterline(_)
            | OpKind::Zlevel(_)
            | OpKind::Adaptive(_)
            | OpKind::Engrave(_)
            | OpKind::Vcarve(_)
            | OpKind::Chamfer(_)
            | OpKind::Thread(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => Head::Spindle,
            OpKind::LaserLine(_) | OpKind::LaserFill(_) => Head::Laser,
        }
    }
}

/// What an operation's `tool` names in a job.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolRef<'a> {
    Cutter(&'a ToolEntry),
    Laser(&'a LaserEntry),
}

impl ToolRef<'_> {
    pub fn head(&self) -> Head {
        match self {
            ToolRef::Cutter(_) => Head::Spindle,
            ToolRef::Laser(_) => Head::Laser,
        }
    }
}

impl Job {
    pub fn laser(&self, id: &str) -> Option<&LaserEntry> {
        self.lasers.iter().find(|l| l.id == id)
    }

    /// The cutting tool or laser with id `id` (a valid job has at most one of the two).
    pub fn tool_ref(&self, id: &str) -> Option<ToolRef<'_>> {
        self.tool(id)
            .map(ToolRef::Cutter)
            .or_else(|| self.laser(id).map(ToolRef::Laser))
    }

    /// The message of [`head_problem`] for `op`, or `None` when its tool is of the kind the
    /// operation works with, or names nothing (an `unknown_reference`, reported elsewhere).
    pub fn operation_head_problem(&self, op: &Operation) -> Option<String> {
        let has = self.tool_ref(&op.tool)?.head();
        head_problem(&op.id, op.kind.name(), op.kind.head(), &op.tool, has)
    }
}

/// The `unsupported` message for operation `op_id` of kind `kind`, which works with the head
/// `needs`, when its tool `tool_id` is for the head `has`; `None` when they agree.
pub fn head_problem(
    op_id: &str,
    kind: &str,
    needs: Head,
    tool_id: &str,
    has: Head,
) -> Option<String> {
    (needs != has).then(|| {
        format!(
            "operation `{op_id}` ({kind}) is a {} and `{tool_id}` is a {}; choose a {} for it",
            needs.operation_name(),
            has.tool_name(),
            needs.tool_name(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_laser_operation_given_a_cutter_and_a_spindle_operation_given_a_laser_are_named() {
        assert_eq!(
            head_problem("burn", "laser_cut", Head::Laser, "flat6", Head::Spindle).unwrap(),
            "operation `burn` (laser_cut) is a laser operation and `flat6` is a cutting tool; \
             choose a laser for it"
        );
        assert_eq!(
            head_problem("rough", "pocket", Head::Spindle, "diode", Head::Laser).unwrap(),
            "operation `rough` (pocket) is a spindle operation and `diode` is a laser; choose a \
             cutting tool for it"
        );
        assert_eq!(
            head_problem("rough", "pocket", Head::Spindle, "flat6", Head::Spindle),
            None
        );
        assert_eq!(
            head_problem("burn", "laser_cut", Head::Laser, "diode", Head::Laser),
            None
        );
    }
}
