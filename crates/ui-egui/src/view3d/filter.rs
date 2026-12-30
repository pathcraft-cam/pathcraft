//! The kinds of things the 3D view picks, and the selection filter of the geometry mode
//! (M2c.12, architecture §9.1).
//!
//! The kinds are [`PickKind`]'s variants: parts, the faces of a 3D part (M2h.11), a STEP
//! part's B-rep edges (M2j.17), drawing contours, the full circles among them and toolpath
//! segments today; the stock, fixtures and keep-outs come as further variants, and [`PickKinds`] is a set of them, so nothing about the filter's shape
//! changes when one is added.
//!
//! Outside the geometry mode there is no filter: the pick rules of M2b.6 (`super::pick`) decide
//! what a click and the hover pick (a line beats a part, the nearest line on screen wins).
//!
//! While an operation's geometry is chosen (M2d.1, [`super::Choosing`]), the mode's banner shows
//! one chip per kind the operation can use ([`usable_by`]), all on at the start of each choosing
//! and not remembered afterwards (`crate::geometry_mode`). A chip switched off leaves its kind
//! out of the click and the hover: its contours are greyed in the view, and a click passes
//! through them to the nearest contour of a kind still on. With one usable kind there is no
//! chip. A circle is its own kind only for an operation that can use circles (drill, thread
//! milling); for the others it is a contour like any other.

use super::pick::Picked;

/// A kind of thing the 3D view picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PickKind {
    /// A 3D part (a solid of the scene).
    Part,
    /// A contour of a 2D drawing.
    Contour,
    /// A contour of a 2D drawing that is a full circle (`view.scene`'s `curve_circles`): its
    /// own kind while an operation that can use circles chooses its geometry.
    Circle,
    /// A segment of the toolpath (the preview's, or the playback's).
    Segment,
    /// A face of a 3D part (M2h.11: a STEP part's B-rep face): picked while an operation that
    /// reads faces chooses its geometry.
    Face,
    /// A B-rep edge of a STEP part (M2j.17): picked while a chamfer on a 3D part chooses its
    /// edges, a click taking the edge's whole chain round the outline.
    Edge,
}

impl PickKind {
    /// Every kind, in the chips' order.
    pub const ALL: [PickKind; 6] = [
        PickKind::Part,
        PickKind::Face,
        PickKind::Edge,
        PickKind::Circle,
        PickKind::Contour,
        PickKind::Segment,
    ];

    /// The kind of a pick, by what it is alone: a contour is a [`PickKind::Contour`] (whether
    /// it is a circle the drawing says, [`super::Choosing::kind_of`]).
    pub fn of(p: &Picked) -> PickKind {
        match p {
            // A copy of a part placed by nesting is a part (M5.20).
            Picked::Part { .. } | Picked::Instance { .. } => PickKind::Part,
            Picked::Contour { .. } => PickKind::Contour,
            Picked::Face { .. } => PickKind::Face,
            Picked::Edge { .. } => PickKind::Edge,
            Picked::Segment(_) => PickKind::Segment,
        }
    }

    /// The chip's text.
    pub fn label(self) -> &'static str {
        match self {
            PickKind::Part => "Parts",
            PickKind::Contour => "Contours",
            PickKind::Circle => "Circles",
            PickKind::Segment => "Toolpath segments",
            PickKind::Face => "Faces",
            PickKind::Edge => "Edges",
        }
    }

    /// The chip's accessibility name (and the tests' handle).
    pub const fn name(self) -> &'static str {
        match self {
            PickKind::Part => "Pick parts",
            PickKind::Contour => "Pick contours",
            PickKind::Circle => "Pick circles",
            PickKind::Segment => "Pick toolpath segments",
            PickKind::Face => "Pick faces",
            PickKind::Edge => "Pick edges",
        }
    }

    /// The kind in running text: "contours".
    pub fn words(self) -> &'static str {
        match self {
            PickKind::Part => "parts",
            PickKind::Contour => "contours",
            PickKind::Circle => "circles",
            PickKind::Segment => "toolpath segments",
            PickKind::Face => "faces",
            PickKind::Edge => "edges",
        }
    }

    fn bit(self) -> u32 {
        match self {
            PickKind::Part => 1,
            PickKind::Contour => 1 << 1,
            PickKind::Segment => 1 << 2,
            PickKind::Circle => 1 << 3,
            PickKind::Face => 1 << 4,
            PickKind::Edge => 1 << 5,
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

    /// Whether a pick is of a kind in the set ([`PickKind::of`]).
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

    /// How many kinds the set holds.
    pub fn len(self) -> usize {
        self.iter().count()
    }

    /// The kinds in the set, in [`PickKind::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = PickKind> {
        PickKind::ALL.into_iter().filter(move |k| self.contains(*k))
    }

    /// The set in words: "circles and contours", "nothing".
    pub fn words(self) -> String {
        let w: Vec<&str> = self.iter().map(PickKind::words).collect();
        match w.as_slice() {
            [] => "nothing".to_owned(),
            [one] => (*one).to_owned(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }
}

/// What an operation's geometry choice can use, by its kind (`profile`, `drill`): a profile's,
/// pocket's, adaptive clearing's, chamfer's, engraving's and laser's are contours of a drawing; a
/// drill's and a thread milling's are its full circles and its contours (it drills or threads
/// the circles among them and says which others it leaves); a waterline's and a raster's are the
/// faces of a 3D part (M2h.11, M2m.5; of the operations the job format lets select faces,
/// `pathcraft_job::OpKind::reads_faces`, those whose strategy cuts them,
/// `pathcraft_strategy::cuts_faces`); a chamfer's are a drawing's contours or a STEP part's
/// B-rep edges (M2j.17; `OpKind::reads_edges`, `pathcraft_strategy::cuts_edges`), the geometry
/// mode keeping the kind its part has; facing and the other 3D operations work on a whole
/// part. The 2D kinds and the kinds that read faces have a geometry choice in the 3D view
/// (`crate::geometry_mode`). A pocket on a 3D part picks faces instead ([`usable_on`]).
pub fn usable_by(op_kind: &str) -> PickKinds {
    match op_kind {
        "waterline" | "dropcutter" => PickKinds::of(&[PickKind::Face]),
        "drill" | "thread" => PickKinds::of(&[PickKind::Circle, PickKind::Contour]),
        // A chamfer bevels a drawing's contours or a STEP part's picked edges (M2j.17): the
        // geometry mode keeps the one its part has.
        "chamfer" => PickKinds::of(&[PickKind::Contour, PickKind::Edge]),
        "profile" | "pocket" | "adaptive" | "engrave" | "vcarve" | "laser_line" | "laser_fill" => {
            PickKinds::of(&[PickKind::Contour])
        }
        _ => PickKinds::of(&[PickKind::Part]),
    }
}

/// What an operation of `op_kind` can use on its geometry part, `solid` when that is a 3D part:
/// [`usable_by`], except that a pocket on a 3D part picks its floor and walls (M2j.9), a
/// profile its loops of walls (M2j.10) and a chamfer its bands of slopes (M2j.11) or a STEP
/// part's edges (M2j.17), where on a drawing they pick contours. Which of a chamfer's two the
/// geometry mode picks is the mode's choice (`geometry_mode`: the job's faces stay faces, else
/// edges where the part has them).
pub fn usable_on(op_kind: &str, solid: bool) -> PickKinds {
    match op_kind {
        "pocket" | "profile" if solid => PickKinds::of(&[PickKind::Face]),
        "chamfer" if solid => PickKinds::of(&[PickKind::Face, PickKind::Edge]),
        _ => usable_by(op_kind),
    }
}
