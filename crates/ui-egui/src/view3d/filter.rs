//! The selection filter (M2c.12, architecture §9.1): which kinds of things a click and the hover
//! highlight in the 3D view pick. A button over the canvas's top right corner (a funnel) opens
//! a popover with one checkbox per kind; the button is drawn in the accent, with a dot, and its
//! accessibility description says what it picks, whenever a kind it could pick is off.
//!
//! The kinds are [`PickKind`]'s variants: parts, drawing contours and toolpath segments today;
//! STEP faces and edges, the stock, fixtures and keep-outs (and locked parts with M5's nesting)
//! come as further variants, and [`PickKinds`] is a set of them, so nothing about the filter's
//! shape changes when one is added.
//!
//! The filter is the view's own state, like *Part*, *Stock* and the legend's classes: it runs
//! no command (`crate::actions::LOCAL`) and is not kept in `ui.json` (none of the view's
//! switches is); a new session picks everything.
//!
//! While an operation's geometry is chosen (M2d.1, [`super::Choosing`]) the filter is narrowed
//! to what that operation can use ([`usable_by`]): the other kinds are off, their checkboxes
//! greyed out with a tooltip saying why, and they cannot be switched on; among the usable ones
//! the user chooses freely. The filter from before the choosing is kept and comes back when the
//! choosing ends, however it ends (*Done*, *Cancel*, Escape, the editor's *Reset all* or *Close*,
//! another item selected): the view restores it when the shell stops telling it what is chosen
//! ([`super::View3d::set_choosing`]). When the filter from before has none of the usable kinds
//! on, they are all switched on, so a click always does something.
//!
//! The pick rules of M2b.6 (`super::pick`) apply within the filter: a line beats a part, the
//! nearest line on screen wins, ties as there. A part the filter leaves out is still drawn, so
//! it still hides the lines behind it: what cannot be seen is not picked.

use super::pick::Picked;

/// A kind of thing the 3D view picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PickKind {
    /// A 3D part (a solid of the scene).
    Part,
    /// A contour of a 2D drawing.
    Contour,
    /// A segment of the toolpath (the preview's, or the playback's).
    Segment,
}

impl PickKind {
    /// Every kind, in the popover's order.
    pub const ALL: [PickKind; 3] = [PickKind::Part, PickKind::Contour, PickKind::Segment];

    /// The kind of a pick.
    pub fn of(p: &Picked) -> PickKind {
        match p {
            // A copy of a part placed by nesting is a part (M5.20).
            Picked::Part { .. } | Picked::Instance { .. } => PickKind::Part,
            Picked::Contour { .. } => PickKind::Contour,
            Picked::Segment(_) => PickKind::Segment,
        }
    }

    /// The checkbox's text in the popover.
    pub fn label(self) -> &'static str {
        match self {
            PickKind::Part => "Parts",
            PickKind::Contour => "Drawing contours",
            PickKind::Segment => "Toolpath segments",
        }
    }

    /// The checkbox's accessibility name (and the tests' handle).
    pub fn name(self) -> &'static str {
        match self {
            PickKind::Part => "Pick parts",
            PickKind::Contour => "Pick drawing contours",
            PickKind::Segment => "Pick toolpath segments",
        }
    }

    /// The kind in running text: "parts".
    pub fn words(self) -> &'static str {
        match self {
            PickKind::Part => "parts",
            PickKind::Contour => "drawing contours",
            PickKind::Segment => "toolpath segments",
        }
    }

    fn bit(self) -> u32 {
        match self {
            PickKind::Part => 1,
            PickKind::Contour => 1 << 1,
            PickKind::Segment => 1 << 2,
        }
    }
}

/// A set of [`PickKind`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PickKinds(u32);

impl Default for PickKinds {
    /// Everything.
    fn default() -> Self {
        PickKinds::all()
    }
}

impl PickKinds {
    pub const NONE: PickKinds = PickKinds(0);

    /// Every kind.
    pub fn all() -> PickKinds {
        PickKinds::of(&PickKind::ALL)
    }

    pub fn of(kinds: &[PickKind]) -> PickKinds {
        PickKinds(kinds.iter().fold(0, |m, k| m | k.bit()))
    }

    pub fn contains(self, kind: PickKind) -> bool {
        self.0 & kind.bit() != 0
    }

    /// Whether a pick is of a kind in the set.
    pub fn allows(self, p: &Picked) -> bool {
        self.contains(PickKind::of(p))
    }

    /// The set with `kind` in it (`on`) or not.
    pub fn with(self, kind: PickKind, on: bool) -> PickKinds {
        if on {
            PickKinds(self.0 | kind.bit())
        } else {
            PickKinds(self.0 & !kind.bit())
        }
    }

    pub fn and(self, o: PickKinds) -> PickKinds {
        PickKinds(self.0 & o.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The kinds in the set, in [`PickKind::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = PickKind> {
        PickKind::ALL.into_iter().filter(move |k| self.contains(*k))
    }

    /// The set in words: "parts and toolpath segments", "nothing".
    pub fn words(self) -> String {
        let w: Vec<&str> = self.iter().map(PickKind::words).collect();
        match w.as_slice() {
            [] => "nothing".to_owned(),
            [one] => (*one).to_owned(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }
}

/// What an operation's geometry choice can use, by its kind (`profile`, `facing`): a profile's,
/// pocket's, adaptive clearing's, chamfer's, engraving's and drill's are contours of a drawing
/// (a drill drills the full circles among them; the scene does not mark circles apart, so they are contours here);
/// facing and the 3D operations work on a whole part. Only these 2D kinds have a geometry
/// choice in the 3D view today (`crate::geometry_mode`).
pub fn usable_by(op_kind: &str) -> PickKinds {
    match op_kind {
        "profile" | "pocket" | "adaptive" | "chamfer" | "drill" | "engrave" | "vcarve"
        | "laser_line" | "laser_fill" => PickKinds::of(&[PickKind::Contour]),
        _ => PickKinds::of(&[PickKind::Part]),
    }
}

/// While an operation's geometry is chosen: what it can use, and the filter from before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Narrowed {
    usable: PickKinds,
    before: PickKinds,
}

/// The view's selection filter: the kinds picked now, and while an operation's geometry is
/// chosen, what it can use and the filter to restore (module docs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionFilter {
    kinds: PickKinds,
    narrowed: Option<Narrowed>,
}

impl SelectionFilter {
    /// The kinds a click and the hover pick now.
    pub fn kinds(&self) -> PickKinds {
        self.kinds
    }

    /// The kinds that can be switched on now: every kind, or while an operation's geometry is
    /// chosen, what it can use.
    pub fn usable(&self) -> PickKinds {
        self.narrowed.map_or_else(PickKinds::all, |n| n.usable)
    }

    /// Whether an operation's geometry is chosen (the filter is narrowed to what it can use).
    pub fn is_narrowed(&self) -> bool {
        self.narrowed.is_some()
    }

    /// The button's mark: a kind that could be picked now is off.
    pub fn is_filtering(&self) -> bool {
        self.kinds != self.usable()
    }

    /// Switches `kind` on or off; switching on a kind the operation whose geometry is chosen
    /// cannot use is refused (`false`).
    pub fn set(&mut self, kind: PickKind, on: bool) -> bool {
        if on && !self.usable().contains(kind) {
            return false;
        }
        self.kinds = self.kinds.with(kind, on);
        true
    }

    /// An operation's geometry is chosen and it can use `usable`: the filter keeps only those
    /// (all of them when it had none of them on) and remembers what it was. Narrowed already
    /// (another operation's choosing took over), it starts again from the filter of before.
    pub fn narrow(&mut self, usable: PickKinds) {
        let before = self.narrowed.map_or(self.kinds, |n| n.before);
        let kept = before.and(usable);
        self.kinds = if kept.is_empty() { usable } else { kept };
        self.narrowed = Some(Narrowed { usable, before });
    }

    /// The choosing ended: the filter from before it comes back.
    pub fn restore(&mut self) {
        if let Some(n) = self.narrowed.take() {
            self.kinds = n.before;
        }
    }

    /// The button's accessibility description and tooltip: what a click picks now.
    pub fn describe(&self) -> String {
        let what = self.kinds.words();
        match (self.narrowed.is_some(), self.is_filtering()) {
            (false, false) => format!("Selection filter: a click picks everything ({what})"),
            (false, true) => format!("Selection filter on: a click picks only {what}"),
            (true, false) => format!(
                "Selection filter: while geometry is chosen, a click picks what the operation \
                 can use ({what})"
            ),
            (true, true) => format!(
                "Selection filter on: while geometry is chosen, a click picks only {what} of \
                 what the operation can use ({})",
                self.usable().words()
            ),
        }
    }
}
