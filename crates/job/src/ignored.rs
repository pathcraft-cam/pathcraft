//! The shared operation fields each kind ignores (D165, architecture §3, "Format rules"): a
//! field the operation's kind does not read is an error naming the field and the kind, never a
//! value that reads as if it took effect (golden rule 2).
//!
//! The table follows what each strategy and the linking read: a drill reads its top and bottom
//! and plunges (no levels, allowances, entry, leads, ramp or lead feed); facing cuts the stock
//! top from outside it (no wall allowance, no leads); a raster follows the part in one pass (no
//! top, no levels, no leads); a waterline and a chamfer lead in only; Z-level roughing has no
//! leads; adaptive clearing and V-carving make their own entries and have no waste side; an
//! engraving runs on its lines (no allowances, no leads); thread milling cuts the profile on
//! its own helix and leads. Profile and pocket read every shared field. The laser kinds'
//! fields are checked by their own rules (`check_laser_operation`), and the rotary kinds are
//! not machined by this build (`unsupported_axis_mode`), so neither has a row here.
//!
//! `Job::validate` reports a field of the table that is set as `ignored_field` at its pointer,
//! unless a kind's own check has already reported it with its reason. The desktop app's
//! editors offer none of these fields (its test checks them against this table).

use crate::job::Entry;
use crate::job::OpKind;
use crate::job::Operation;

/// A shared field of an operation that a kind may ignore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SharedField {
    Top,
    StepDown,
    AllowanceXy,
    AllowanceZ,
    RampFeed,
    LeadFeed,
    /// A ramp or helix entry (`plunge`, the default, is no field set).
    Entry,
    LeadIn,
    LeadOut,
}

use SharedField::*;

impl SharedField {
    /// Every shared field the table knows.
    pub const ALL: [SharedField; 9] = [
        Top,
        StepDown,
        AllowanceXy,
        AllowanceZ,
        RampFeed,
        LeadFeed,
        Entry,
        LeadIn,
        LeadOut,
    ];

    /// Its pointer within the operation (`/heights/step_down`).
    pub fn pointer(self) -> &'static str {
        match self {
            Top => "/heights/top",
            StepDown => "/heights/step_down",
            AllowanceXy => "/heights/allowance_xy",
            AllowanceZ => "/heights/allowance_z",
            RampFeed => "/feeds/ramp",
            LeadFeed => "/feeds/lead",
            Entry => "/linking/entry",
            LeadIn => "/linking/lead_in",
            LeadOut => "/linking/lead_out",
        }
    }

    /// Its name as a file writes it (`heights.step_down`).
    pub fn name(self) -> &'static str {
        match self {
            Top => "heights.top",
            StepDown => "heights.step_down",
            AllowanceXy => "heights.allowance_xy",
            AllowanceZ => "heights.allowance_z",
            RampFeed => "feeds.ramp",
            LeadFeed => "feeds.lead",
            Entry => "linking.entry",
            LeadIn => "linking.lead_in",
            LeadOut => "linking.lead_out",
        }
    }

    /// Whether `op` sets it: a value written, or an entry other than `plunge`.
    pub fn is_set(self, op: &Operation) -> bool {
        match self {
            Top => op.heights.top.is_some(),
            StepDown => op.heights.step_down.is_some(),
            AllowanceXy => op.heights.allowance_xy.is_some(),
            AllowanceZ => op.heights.allowance_z.is_some(),
            RampFeed => op.feeds.ramp.is_some(),
            LeadFeed => op.feeds.lead.is_some(),
            Entry => op.linking.entry != Entry::Plunge,
            LeadIn => op.linking.lead_in.is_some(),
            LeadOut => op.linking.lead_out.is_some(),
        }
    }
}

impl OpKind {
    /// The shared fields this kind ignores (module docs). Every kind is listed.
    pub fn ignored_fields(&self) -> &'static [SharedField] {
        match self {
            OpKind::Profile(_) | OpKind::Pocket(_) => &[],
            OpKind::Facing(_) => &[AllowanceXy, LeadFeed, LeadIn, LeadOut],
            OpKind::Chamfer(_) | OpKind::Waterline(_) => &[LeadOut],
            OpKind::Drill(_) | OpKind::Thread(_) => &[
                StepDown,
                AllowanceXy,
                AllowanceZ,
                RampFeed,
                LeadFeed,
                Entry,
                LeadIn,
                LeadOut,
            ],
            OpKind::Dropcutter(_) => &[Top, StepDown, LeadFeed, LeadIn, LeadOut],
            OpKind::Zlevel(_) => &[LeadFeed, LeadIn, LeadOut],
            OpKind::Adaptive(_) => &[RampFeed, LeadFeed, Entry, LeadIn, LeadOut],
            OpKind::Engrave(_) => &[AllowanceXy, AllowanceZ, LeadFeed, LeadIn, LeadOut],
            OpKind::Vcarve(_) => &[
                AllowanceXy,
                AllowanceZ,
                RampFeed,
                LeadFeed,
                Entry,
                LeadIn,
                LeadOut,
            ],
            // Their own rules (module docs).
            OpKind::LaserLine(_)
            | OpKind::LaserFill(_)
            | OpKind::RotaryRough(_)
            | OpKind::RotaryFinish(_) => &[],
        }
    }
}

/// The message for `field` set on an operation of kind `kind` (its file name, `drill`).
pub fn ignored_message(kind: &str, field: SharedField) -> String {
    format!(
        "`{}` has no effect on a `{kind}` operation, whose kind does not read it: remove it",
        field.name()
    )
}
