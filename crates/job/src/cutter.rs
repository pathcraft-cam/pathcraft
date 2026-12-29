//! Which cutter shapes an operation kind cuts with, and the check that its `tool` has one
//! (architecture §3, "Tool").
//!
//! Every operation kind lists every cutter kind ([`OpKind::takes_cutter`]), so a new operation
//! or cutter kind has to decide. An operation given a cutter its kind does not take is
//! `unsupported` at its `tool`, never planned as if it were another shape (AGENTS.md rule 2):
//! [`Job::validate`] runs the check for every operation, the strategies' `Context::from_job`
//! and `strategy::plan` again, and [`cutter_problem`] is the one wording of it.
//!
//! `engrave` cuts with the end mills, V-bits and engravers, V-carving with V-bits only,
//! `chamfer` with a chamfer mill or a V-bit, a profile with `isolation` passes (M5.9) with a
//! flat end mill, a V-bit or an engraver; every other kind refuses the cone kinds (V-bit,
//! chamfer mill, engraver). Facing, profile, pocket and drill narrow the check further when
//! they are planned: they cut with a flat end mill only (`strategy::flat_end_mill`). The thread
//! mill cuts threads (`thread`, M5.44) and nothing else, and `thread` takes nothing else: its
//! teeth are wider than its neck, which no other operation models, and the message says so.
//! The drill (D151) is taken by no operation yet: the `drill` operation takes it once the
//! oracle sweeps its point (roadmap M2l.22, M2l.23).

use crate::job::Job;
use crate::job::OpKind;
use crate::job::Operation;
use pathcraft_tool::Cutter;

impl OpKind {
    /// Whether the kind may be given a cutter of `c`'s shape. Every kind and shape is listed.
    pub fn takes_cutter(&self, c: &Cutter) -> bool {
        let end_mill = match c {
            Cutter::Flat { .. } | Cutter::Ball { .. } | Cutter::Bull { .. } => true,
            Cutter::Vbit { .. }
            | Cutter::Chamfer { .. }
            | Cutter::Engraver { .. }
            | Cutter::ThreadMill { .. }
            | Cutter::Drill { .. } => false,
        };
        // No operation takes a drill yet (D151: the `drill` operation will, roadmap M2l.23).
        if matches!(c, Cutter::Drill { .. }) {
            return false;
        }
        // Only `thread` models the thread mill, whose teeth overhang its neck
        // (`Cutter::is_undercut`), and it cuts with nothing else.
        let thread_mill = matches!(c, Cutter::ThreadMill { .. });
        if thread_mill || matches!(self, OpKind::Thread(_)) {
            return thread_mill && matches!(self, OpKind::Thread(_));
        }
        match self {
            // Isolation (M5.9) cuts as wide as the cutter is at the depth: a V-bit's or an
            // engraver's line around the copper, or a flat end mill's.
            OpKind::Profile(p) if p.isolation.is_some() => matches!(
                c,
                Cutter::Flat { .. } | Cutter::Vbit { .. } | Cutter::Engraver { .. }
            ),
            OpKind::Facing(_)
            | OpKind::Profile(_)
            | OpKind::Pocket(_)
            | OpKind::Adaptive(_)
            | OpKind::Drill(_)
            | OpKind::Dropcutter(_)
            | OpKind::Waterline(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => end_mill,
            // Adaptive passes are planned for a flat end mill, as the `adaptive` kind's.
            OpKind::Zlevel(z) if z.adaptive.is_some() => matches!(c, Cutter::Flat { .. }),
            OpKind::Zlevel(_) => end_mill,
            // A line as wide as the cutter is at the engraving depth: every shape whose tip
            // cuts a line. A chamfer mill's flank bevels edges (`chamfer`, roadmap M5.5).
            OpKind::Engrave(_) => match c {
                Cutter::Flat { .. }
                | Cutter::Ball { .. }
                | Cutter::Bull { .. }
                | Cutter::Vbit { .. }
                | Cutter::Engraver { .. } => true,
                Cutter::Chamfer { .. } | Cutter::ThreadMill { .. } | Cutter::Drill { .. } => false,
            },
            // The walls come from the bit's angle: an end mill has none, and a chamfer mill or
            // an engraver is ground for other work (`pathcraft_tool::Cutter`).
            OpKind::Vcarve(_) => matches!(c, Cutter::Vbit { .. }),
            // The flank bevels the edge; an engraver is ground to engrave with its tip flat.
            OpKind::Chamfer(_) => match c {
                Cutter::Chamfer { .. } | Cutter::Vbit { .. } => true,
                Cutter::Flat { .. }
                | Cutter::Ball { .. }
                | Cutter::Bull { .. }
                | Cutter::Engraver { .. }
                | Cutter::ThreadMill { .. }
                | Cutter::Drill { .. } => false,
            },
            // Answered above.
            OpKind::Thread(_) => false,
            // A laser kind burns with a laser, never a cutter (`head`).
            OpKind::LaserLine(_) | OpKind::LaserFill(_) => false,
        }
    }

    /// The cutters the kind cuts with, in words: "flat end mills".
    pub fn cutters_taken(&self) -> &'static str {
        match self {
            OpKind::Profile(p) if p.isolation.is_some() => {
                "flat end mills, V-bits and engravers when it has `isolation` passes"
            }
            OpKind::Facing(_)
            | OpKind::Profile(_)
            | OpKind::Pocket(_)
            | OpKind::Adaptive(_)
            | OpKind::Drill(_) => "flat end mills",
            OpKind::Zlevel(z) if z.adaptive.is_some() => {
                "flat end mills when it has `adaptive` passes"
            }
            OpKind::Dropcutter(_)
            | OpKind::Waterline(_)
            | OpKind::Zlevel(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => "flat, ball and bull-nose end mills",
            OpKind::Engrave(_) => "end mills, V-bits and engravers",
            OpKind::Vcarve(_) => "V-bits",
            OpKind::Chamfer(_) => "chamfer mills and V-bits",
            OpKind::Thread(_) => "thread mills",
            OpKind::LaserLine(_) | OpKind::LaserFill(_) => "no cutter: it burns with a laser",
        }
    }
}

/// Whether a program PathCraft writes may call a tool of `c`'s shape, so that the verifier is
/// given it: some operation kind cuts with it (the end mills, the V-bit for `engrave`, `vcarve`
/// and `chamfer`, the chamfer mill for `chamfer`, the engraver for `engrave`, the thread mill
/// for `thread`): every shape but the drill, which no operation takes yet. Every shape is
/// listed, and a shape some [`OpKind::takes_cutter`] takes must be true here (the tests check
/// both ways).
pub fn some_operation_takes(c: &Cutter) -> bool {
    match c {
        Cutter::Flat { .. } | Cutter::Ball { .. } | Cutter::Bull { .. } => true,
        Cutter::Vbit { .. } | Cutter::Chamfer { .. } | Cutter::Engraver { .. } => true,
        Cutter::ThreadMill { .. } => true,
        // No operation takes a drill yet (roadmap M2l.23).
        Cutter::Drill { .. } => false,
    }
}

impl Job {
    /// The message of [`cutter_problem`] for `op`, or `None` when its kind takes its tool's
    /// cutter, or its `tool` names no cutting tool (a laser is `head`'s concern, an unknown id
    /// an `unknown_reference`, both reported elsewhere).
    pub fn operation_cutter_problem(&self, op: &Operation) -> Option<String> {
        // A laser kind given a cutter is the head's problem, said once (`head`).
        if op.kind.head() == crate::Head::Laser {
            return None;
        }
        let tool = &self.tool(&op.tool)?.tool;
        cutter_problem(
            &op.kind,
            &tool.cutter,
            &format!("operation `{}` ({})", op.id, op.kind.name()),
            &format!("tool `{}`", op.tool),
        )
    }
}

/// The `unsupported` message for the operation described as `operation` (of kind `kind`) given
/// the tool described as `tool` with cutter `cutter`; `None` when the kind takes the cutter.
pub fn cutter_problem(
    kind: &OpKind,
    cutter: &Cutter,
    operation: &str,
    tool: &str,
) -> Option<String> {
    (!kind.takes_cutter(cutter)).then(|| {
        let why = match cutter {
            Cutter::ThreadMill { .. } => {
                "; a thread mill cuts threads (`thread`) only: its teeth are wider than its neck, \
                 which no other operation models"
            }
            Cutter::Drill { .. } => "; no operation drills with a drill yet",
            _ => "",
        };
        format!(
            "{operation} does not cut with {}s, and {tool} is one (cutter kind `{}`); {} cuts \
             with {}{why}",
            cutter.kind_name(),
            cutter.kind(),
            kind.name(),
            kind.cutters_taken()
        )
    })
}
