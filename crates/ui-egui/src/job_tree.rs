//! The job tree (M2b.17, UX-10, D56; architecture §9.1): the left panel, one tree in the order
//! work is done in the shop.
//!
//! * **Job** (M2f.3, D62): the job itself, its name as the row's value; selected while no
//!   other node is ([`JOB`], [`Selection::None`]), its inspector the job's own editor.
//! * **Machine**: the job's machine.
//! * **Tools**: the job's tools, each with its link to the user's tool library (M2d.8).
//! * **Parts**: the job's parts.
//! * **Each setup**, in two groups and its program (M2c.6): its **properties** (its **stock**,
//!   **origin**, **workholding** and **clearance**), its **operations** in run order, and its
//!   **program** (the calculated program, the G-code tab and the export state).
//!
//! **Headings and groups** (M2c.6, the owner's review 2): the top-level nodes (the Job, Machine,
//! Tools, Parts, each setup, and a new setup while its editor is open) are headings ([`Row::heading`]):
//! drawn in the title size and the heading colour, with a gap and a thin line above each but
//! the first, still rows that select their node under the same labels. Under a setup, its
//! properties are one group, "Properties", which starts **folded** (they are chosen in the
//! setup's editor when it is added, the setup's row opens that editor, and four rows per setup
//! were what made the tree hard to read); folded, its row shows the stock, the one value a
//! setup is told apart by. Its operations are a group of their own, "Operations" with their
//! count, unfolded; the new operation's row and the placeholder for one are in it. The
//! **Program** follows the two groups, outside them, at the setup's level: it is the result of
//! the whole setup (the properties shape it as much as the operations), and it stays in view
//! with the operations folded. A group row selects like any node ([`Selection::Group`]): the
//! properties show the setup's editor, the operations their name and count (M2f.4).
//! A node selected while a fold hides it (Locate, a pick in the 3D view, a ribbon button, a
//! new item) unfolds the rows above it ([`Shell::tree_ancestors`]).
//!
//! **One setup stays quiet** (M2c.10, the owner's review 2, point 2): while the job has one
//! setup, or none yet, and no second is being added ([`Shell::quiet_setup`]), it looks like a
//! job without the setup concept. The setup has no row: its properties, its operations and its
//! program are headings of the job, one level up, their rows under them; the setup's node gives
//! way to its properties, which show the same editor ([`Shell::settle_quiet`]), so nothing
//! selected points at a row that is not there. The rest of the UI says "setup" only with two:
//! the properties' editor asks no name and its row has no bin, its buttons say "properties"
//! ([`crate::editors::APPLY_PROPERTIES`]); headings, hints, tooltips, the bottom panel, the
//! status bar and the export's notes and file name name the program or
//! the stock instead. A new job's first setup is the job's stock and origin: its placeholder
//! reads "Choose the stock and origin", and the editor names the setup `top`. The Job tab's
//! *Add setup* (its tooltip saying what a setup is) is where a second comes from; with two or
//! more each setup is a heading with its groups under it and a bin, and removing one returns
//! the quiet view. The quiet setup has no row and so no bin: the job's only setup is its stock
//! and origin, which a new job starts over. Only the display is quiet: the setup stays in the job,
//! tool axis and all. Tests: `job_tree/quiet_tests.rs`.
//!
//! Selecting a row selects its node ([`Selection`]): the inspector edits it with the editor
//! of that node, and a setup's node (the setup, a group or an item of it, an operation, its
//! program) makes that setup the active one. The tree is the setup selector; there is no
//! other. A row only selects: it runs no command, and every edit stays an editor's command, but
//! for the structure edits below: deleting, the run order and switching on and off (D62).
//!
//! **Deleting** (M2f.2, D62: the job tree deletes, nothing else does): every row of a tool, a
//! part, a setup (shown with two or more) or an operation has a bin at its right end
//! ([`bin_of`]: "Remove part plate"), drawn dimmed until its row is hovered or selected
//! (M2g.4, the owner's review 4, [`bin_look`]), hidden while a row is dragged, its place
//! kept so the status never moves, with room ([`BIN_GAP`]) between it and the eye before it; *Delete* on the selected or focused row does the same
//! ([`Shell::remove_node`]). Each is one command (`op.remove`, else one `job.edit`; a setup
//! goes with its operations), one undo step, no question; the item's editor's edits go with
//! it. A removal the engine refuses changes nothing and says why in the Messages tab. The
//! machine, a program, a heading, a setup's properties and items, and a placeholder have no
//! bin. Neither the ribbon nor an editor deletes.
//!
//! **Menus** (M2f.5): a right click on a row opens its node's menu ([`crate::context_menu`]), a
//! secondary route to the actions of the node's homes (its bin, eye, switch and run order, the
//! ribbon's creators on a heading, the calculation and export on a program), each under its
//! home button's name.
//! A click into the tree's empty space beside or below its rows ([`SPACE`]), or Escape on a row
//! (which also leaves the tree, M2b.24), selects the Job (M2c.11, M2f.3): the inspector shows
//! the job's own editor, and the active setup stays. A new item's editor stays open until its Add or
//! Cancel.
//!
//! The rows are built as data first ([`Shell::tree_rows`]) and drawn after, one line each, so
//! the tree can be tested without drawing it and walked row by row (keyboard traversal,
//! M2b.24).
//!
//! **What is missing** (M2b.18, UX-11, D56) shows in the tree too, as placeholder rows in the
//! place the thing will be, in the order of the work (the owner on #140): the machine to
//! choose when the job's is not in the machine library, a part while the job has none (unless
//! every operation is a facing, which needs none), a setup while it has none, an operation for
//! a setup without an enabled one, and the calculation of a setup's program while it is not
//! calculated or out of date ([`Todo`], [`Shell::todos`]). A tool is no step of its own: an
//! operation's Tool choice offers the job's tools and those of the user's tool library, and
//! applying the operation copies a library tool into the job, so a job without tools lacks
//! nothing. The job format requires the rest (a setup's stock, material and coordinate
//! origin), so a job never lacks them. The first placeholder is the **next** step: its row
//! reads "Next: import a part" in the accent, outlined; where a fold or the editor of the new
//! item hides it, the row standing for it (the folded node, the new item's row) is marked
//! instead, so exactly one row is the next one while anything is missing. A placeholder never
//! blocks: a setup can be added before a part. Its row only navigates ([`Selection::Todo`]):
//! the inspector shows where the step is done (the new setup's editor, the machine's choice,
//! the parts, the program) and the ribbon shows the tab for it (Geometry to import a part,
//! Toolpaths for an operation and for Calculate). It runs no command
//! (`actions::LOCAL_PREFIXES`).
//!
//! **Failures on their operation** (M2b.18): a calculation that failed marks the operations
//! with blocking findings in their own lines (M2b.12's grouping by operation, through the
//! lines each operation wrote), "failed: gouge into the part (20)"; the setup's other
//! operations read "not verified", and the program carries the verdict. A failure that names
//! no operation (findings of the whole program, an error with no operation) stays on all of
//! them. A folded setup's row shows its program's status.
//!
//! **A status is a badge, its words are read** (the owner's testing): it is drawn as a small
//! badge over the bottom right corner of the row's icon, each status with a glyph of its own
//! in its colour (verified a check, out of date and to verify a clock, switched off a slashed
//! circle, failed a cross, not verified and not calculated an i, warnings a triangle), so that
//! the shape tells it without the colour (WCAG 1.4.1). The row draws no status words, which
//! leaves its name and value the room up to its controls; the words are the tooltip's first
//! status line ("Status: out of date") and part of the row's accessible value ([`Row::text`]).
//!
//! **Out of date, precisely** (M2g.3, the owner's review 4, D77): after an edit, the shell asks
//! the engine which operations of each setup whose program is no longer current the next
//! calculation plans again (`toolpath.plans`, keyed by the session's plan cache, once per
//! version of the job; [`Shell::ask_plans`]). Only those read *out of date*; the rest keep their
//! status. An edit no strategy reads (an operation's feeds, the machine, the order of
//! operations that do not read the material) leaves every plan held; adaptive Z-level alone
//! reads the feeds and the machine (`strategy::reads_feed_cap`), so such an edit puts it out of
//! date. With every plan held the program reads
//! *to verify* ([`ProgramState::ToVerify`]), Calculate posts and verifies it again without
//! planning, and export still recalculates first (D61). Switching an operation off leaves those
//! before it and those that do not read the material as they were. When the engine cannot say
//! (an error), the job's own comparison stands in. Tests: `job_tree/plan_tests.rs`.
//!
//! **Run order** (M2c.7, the owner's review 2): an operation's row is dragged up or down among
//! its setup's operations, a line between the rows showing where it goes; dropped there, it
//! runs `op.move` with its new place ([`drop_gap`], [`move_index`]), exactly what the keys
//! send, one command and one undo step, and it is selected. Dropped anywhere else (outside its
//! setup's operations, onto another setup's) nothing runs, and while the pointer is there it
//! shows that the drop is not allowed: `op.move` can move an operation into another setup, but
//! the tree moves it only within its own. Dragging is pointer-only: *Alt+Up* and *Alt+Down*
//! move the selected operation one place earlier or later ([`MOVE_UP`], [`MOVE_DOWN`]), and the
//! row's tooltip says so. The ribbon has no buttons for these.
//!
//! **Hidden and switched off** (M2g.2, the owner's review 4, D77; M2d.4 before it): hiding is
//! the view's, switching off the job's.
//!
//! * **The eye** on every operation's, every part's and each setup's stock row, left of the
//!   bin's place and always shown since it shows a state: open while the toolpath, the part or
//!   the stock is shown in the 3D view ([`HIDE_OP`], "Hide operation pocket", [`HIDE_PART`],
//!   [`HIDE_STOCK`], toggled), struck while it is hidden ([`SHOW_OP`], [`SHOW_PART`],
//!   [`SHOW_STOCK`], not toggled; [`eye_label`]). *H* on the selected node, with the tree's row
//!   or nothing focused, does the same, and so does its menu's entry. It is view state only
//!   (the workspace's `hidden_ops`, `hidden_parts` and `hidden_rows`, cleared when a job is
//!   opened, never saved): no command, no undo step, no change of the job, of a status or of
//!   the export. The view hides it at once by a mask ([`crate::view3d::View3d::set_ops_hidden`],
//!   [`crate::view3d::View3d::set_parts_hidden`], [`crate::view3d::View3d::set_shown`]): a
//!   hidden part is neither drawn nor picked. The 3D view's header has no *Part* and *Stock*
//!   checkboxes: these eyes are where the parts and the stock are hidden.
//! * **A group's eye**: the Parts, each setup (shown with two or more), its Properties and its
//!   Operations have one ("Hide Parts", "Hide Operations of top"; the Tools have none, nothing
//!   of them is drawn). Struck, it hides everything under it in the view whatever their own
//!   eyes say ([`Shell::hidden_by`]); each row under it keeps its own eye, so showing the group
//!   again shows exactly what was shown before. A row hidden by its group is drawn muted, its
//!   own eye still readable, and says "Hidden by Operations" on hovering it ([`Row::hidden_by`]).
//!   Tests: `job_tree/eye_tests.rs`.
//! * **The *In program* switch** on every operation's row, left of the eye (not in its
//!   inspector: the tree, always in view, holds it and the status): on while the operation is in
//!   the program ([`SWITCH_OFF_OP`], "Switch off
//!   operation pocket", toggled), off while it is not ([`SWITCH_ON_OP`], not toggled); *P* on
//!   the selected operation does the same, and so does its menu's entry. Each runs one
//!   `op.update` of the operation's `enabled`, one undo step, and nothing else: no
//!   calculation. A switched-off operation's row is dimmed, its status "switched off"; the 3D
//!   view hides its toolpath at once by the same mask; its setup is out of date, so export
//!   asks "Program out of date – recalculate?" (D61) and writes only a program the oracle
//!   verified without it. Unapplied edits in the operation's editor stay when either switch
//!   is clicked.
//!
//! Tests: `job_tree/switch_tests.rs`.
//!
//! **Library tools beside the job's** (M2d.8, the owner's review 3; M2i.8): a library's own
//! tools are no nodes of the tree, since a library gets long: the tree has a row for each
//! library the job uses, over the job's tools from it. A library is browsed where a tool is chosen (an
//! operation's Tool choice, M2b.18) and managed in its own window ([`crate::tool_library`]:
//! the Job tab's *Tool library…* and the new tool editor's
//! *From your tool library…*). A job keeps its own copy of every tool (D119). The job's tools
//! stand under the library each comes from (M2i.8: the job's `libraries` in their order, then
//! libraries only its tools name, each a row that opens the library's window at it and says
//! when the library is not on this computer), then under *Not in a library*. Only the job's
//! tools are rows, so a long library does not make the tree long. A tool's row adds a status
//! with an icon drawn in code ([`crate::tool_library::Link`]) only where its copy is not as
//! its group says: **not refreshed** (the library tool has other values), **library <name>
//! missing** or **not in <library> any more** (the copy is edited as the job's own). The words
//! are
//! the row's accessibility text and its tooltip says what it means.
//!
//! Each row's accessibility label names its node ("Setup top", "Operation pocket",
//! "Tool flat6"; [`Row::label`]), which tests and agents click; its text shows the node's name,
//! one key value and its status (review finding E9), cut to the panel's width, never wrapped.
//! Nodes with children fold and unfold with the chevron before them ("Fold Tools of the
//! job"); each setup's properties start folded.

use crate::Shell;
use crate::editors::kind_icon;
use crate::editors::material_text;
use crate::editors::op_kind;
use crate::icons::Icon;
use crate::labels;
use crate::theme;
use crate::units::Units;
use crate::workspace::OpStatus;
use crate::workspace::Selection;
use crate::workspace::SetupGroup;
use crate::workspace::SetupItem;
use egui::Color32;
use egui::Ui;
use serde_json::Value;

/// The height of a row, in points.
pub const ROW_HEIGHT: f32 = 22.0;
/// How far a level of the tree is indented, in points.
pub const INDENT: f32 = 14.0;
/// The room above each heading but the first (M2c.6), in points.
pub const HEADING_GAP: f32 = 9.0;

/// The label of the job's row, the tree's first (M2f.3, D62): it stands for the job itself,
/// selected while no other node is ([`Selection::None`]).
pub const JOB: &str = "The job";
/// The label of the machine's row.
pub const MACHINE: &str = "Machine of the job";
/// The labels of the rows that stand for a group of nodes.
pub const TOOLS: &str = "Tools of the job";
pub const PARTS: &str = "Parts of the job";
/// The rows of items being added (selected while their editor is open).
pub const NEW_TOOL: &str = "New tool";
/// The row of a new laser (M2m.3).
pub const NEW_LASER: &str = "New laser";
/// The start of the label of the row of the job's tools from one library (M2i.8): "Tool
/// library Shop"; a click opens the library's window at it.
pub const TOOL_LIBRARY_ROW: &str = "Tool library ";
/// The row of the job's tools that are in no library (M2i.8).
pub const NOT_IN_A_LIBRARY: &str = "Not in a library";
pub const NEW_SETUP: &str = "New setup";
pub const NEW_OPERATION: &str = "New operation";
/// The start of the label of a row's fold button: "Fold Tools of the job", "Unfold Setup top".
pub const FOLD: &str = "Fold ";
pub const UNFOLD: &str = "Unfold ";
/// The start of a placeholder row's label (M2b.18): "To do: import a part".
pub const TODO: &str = "To do: ";
/// The label of the tree's empty space beside and below its rows (M2c.11): a click there
/// selects the job ([`JOB`], M2f.3), whose inspector is the job's own editor.
pub const SPACE: &str = "Empty space of the job tree";
/// The start of the label of a setup's properties group (M2c.6): "Properties of top". The
/// group starts folded.
pub const PROPERTIES_OF: &str = "Properties of ";
/// The start of the label of a setup's operations group (M2c.6): "Operations of top".
pub const OPERATIONS_OF: &str = "Operations of ";

/// The start of the label of an operation row's bin (M2c.7): "Remove operation pocket".
pub const REMOVE_OP: &str = "Remove operation ";
/// The starts of the labels of the bins on a tool's, a part's and a setup's row (M2f.2):
/// "Remove tool flat6", "Remove part plate", "Remove setup second".
pub const REMOVE_TOOL: &str = "Remove tool ";
/// The bin on a laser's row (M2m.3): "Remove laser diode".
pub const REMOVE_LASER: &str = "Remove laser ";
pub const REMOVE_PART: &str = "Remove part ";
pub const REMOVE_SETUP: &str = "Remove setup ";

/// The bin of `node`'s row (M2f.2, D62: the job tree deletes): the start of its label, the id
/// it removes and what it does in plain words. `None` for a node without one: the machine (a
/// job has one), a program (a result), a collection's heading, a setup's properties and
/// items (a quiet setup's node among them: the job's only setup goes with the job), a new
/// item and a placeholder.
pub fn bin_of(node: &Selection) -> Option<(&'static str, &str, &'static str)> {
    Some(match node {
        Selection::Op(id) => (
            REMOVE_OP,
            id,
            "Removes the operation, with no question: Undo brings it back",
        ),
        Selection::Tool(id) => (
            REMOVE_TOOL,
            id,
            "Removes the tool from the job (your tool library keeps its own), with no \
             question: Undo brings it back",
        ),
        Selection::Laser(id) => (
            REMOVE_LASER,
            id,
            "Removes the laser from the job (your tool library keeps its own), with no \
             question: Undo brings it back",
        ),
        Selection::Part(id) => (
            REMOVE_PART,
            id,
            "Removes the part from the job, with no question: Undo brings it back",
        ),
        Selection::Setup(id) => (
            REMOVE_SETUP,
            id,
            "Removes the setup with its operations, with no question: Undo brings them back",
        ),
        _ => return None,
    })
}
/// The starts of the labels of an operation row's *In program* switch (M2d.4, M2g.2), by what
/// a click does: "Switch off operation pocket" while it is in the program (the switch on),
/// "Switch on operation pocket" while it is not.
pub const SWITCH_OFF_OP: &str = "Switch off operation ";
pub const SWITCH_ON_OP: &str = "Switch on operation ";
/// The starts of the labels of the eye on an operation's and a part's row (M2g.2), by what a
/// click does: "Hide operation pocket" while it is shown in the 3D view (the eye open), "Show
/// operation pocket" while it is hidden (the eye struck).
pub const HIDE_OP: &str = "Hide operation ";
pub const SHOW_OP: &str = "Show operation ";
pub const HIDE_PART: &str = "Hide part ";
pub const SHOW_PART: &str = "Show part ";
/// The eye on a setup's stock row: "Hide stock of top", "Show stock of top".
pub const HIDE_STOCK: &str = "Hide stock of ";
pub const SHOW_STOCK: &str = "Show stock of ";
/// The eyes on the group rows, which hide everything under them in the view: "Hide Parts",
/// "Hide Operations of top", "Hide Properties of top", "Hide Setup second".
pub const HIDE_PARTS: &str = "Hide Parts";
pub const SHOW_PARTS: &str = "Show Parts";
pub const HIDE_OPERATIONS: &str = "Hide Operations of ";
pub const SHOW_OPERATIONS: &str = "Show Operations of ";
pub const HIDE_PROPERTIES: &str = "Hide Properties of ";
pub const SHOW_PROPERTIES: &str = "Show Properties of ";
pub const HIDE_SETUP: &str = "Hide Setup ";
pub const SHOW_SETUP: &str = "Show Setup ";
/// Every eye's label start, hiding and showing: view state, no command.
pub const EYES: &[&str] = &[
    HIDE_OP,
    SHOW_OP,
    HIDE_PART,
    SHOW_PART,
    HIDE_STOCK,
    SHOW_STOCK,
    HIDE_PARTS,
    SHOW_PARTS,
    HIDE_OPERATIONS,
    SHOW_OPERATIONS,
    HIDE_PROPERTIES,
    SHOW_PROPERTIES,
    HIDE_SETUP,
    SHOW_SETUP,
];
/// What a switched-off operation's status means (M2d.4), in its row's tooltip.
pub(crate) const OP_DISABLED: &str = "Not calculated and not in the program; its stock is left \
     to the next operation uncut. The In program switch on its row puts it in again.";
/// What an operation's "not verified" means (M2b.18), in its row's tooltip.
pub(crate) const OP_NOT_VERIFIED: &str = "The program failed verification; no blocking finding \
     listed is in this operation's lines. The Verify tab lists them by operation.";

/// What a node's eye stands for: one item, or a group of rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EyeKind {
    Op,
    Part,
    Stock,
    Group,
}

/// The eye of `node`'s row while it is `hidden` by its own eye: the start of its label by what
/// a click does, the rest of the label, and what it stands for. `None` for a node without one:
/// the job, the machine, the tools (nothing of them is drawn), a setup's other items, a
/// program, a new item and a placeholder.
pub fn eye_label(node: &Selection, hidden: bool) -> Option<(&'static str, String, EyeKind)> {
    let (hide, show, name, kind) = match node {
        Selection::Op(id) => (HIDE_OP, SHOW_OP, id.clone(), EyeKind::Op),
        Selection::Part(id) => (HIDE_PART, SHOW_PART, id.clone(), EyeKind::Part),
        Selection::SetupItem(s, SetupItem::Stock) => {
            (HIDE_STOCK, SHOW_STOCK, s.clone(), EyeKind::Stock)
        }
        Selection::Parts => (HIDE_PARTS, SHOW_PARTS, String::new(), EyeKind::Group),
        Selection::Group(s, SetupGroup::Operations) => {
            (HIDE_OPERATIONS, SHOW_OPERATIONS, s.clone(), EyeKind::Group)
        }
        Selection::Group(s, SetupGroup::Properties) => {
            (HIDE_PROPERTIES, SHOW_PROPERTIES, s.clone(), EyeKind::Group)
        }
        Selection::Setup(s) => (HIDE_SETUP, SHOW_SETUP, s.clone(), EyeKind::Group),
        _ => return None,
    };
    Some((if hidden { show } else { hide }, name, kind))
}

/// A group's name as its row shows it, from its row label: "Parts", "Operations",
/// "Properties", "Setup second" ("Hidden by Operations").
pub fn group_name(label: &str) -> &str {
    if label == PARTS {
        return "Parts";
    }
    for g in [SetupGroup::Operations, SetupGroup::Properties] {
        if label
            .strip_prefix(g.label())
            .is_some_and(|r| r.starts_with(" of "))
        {
            return g.label();
        }
    }
    label
}

/// The keys' actions (M2c.7, no button): the selected operation one place earlier or later in
/// its setup's run order, *Alt+Up* and *Alt+Down*.
pub const MOVE_UP: &str = "Move operation up";
pub const MOVE_DOWN: &str = "Move operation down";
/// An operation's row dragged to another place among its setup's operations (M2c.7).
pub const DRAG_OP: &str = "Drag an operation";
/// The side of a row's bin, in points.
const BIN: f32 = ROW_HEIGHT - 4.0;
/// The size of an operation row's *In program* switch, in points (M2g.2).
const SWITCH_W: f32 = 22.0;
const SWITCH_H: f32 = 12.0;
/// The room between a row's bin and the eye or switch before it (M2g.4), in points: a click
/// meant for one does not land on the other.
pub const BIN_GAP: f32 = 8.0;
/// How strongly a dimmed bin is drawn (M2g.4), of the hint colour.
const BIN_DIM: f32 = 0.6;

/// How a row's bin is drawn (M2g.4, the owner's review 4): always, so a row shows it can be
/// removed, dimmed until the row is hovered or selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinLook {
    Dimmed,
    Full,
}

/// How the bin of a row is drawn: `None` while something is dragged (the bins hide then,
/// M2c.7), [`BinLook::Full`] while its row is `hot` (hovered or selected), else dimmed.
pub fn bin_look(dragging: bool, hot: bool) -> Option<BinLook> {
    match (dragging, hot) {
        (true, _) => None,
        (false, true) => Some(BinLook::Full),
        (false, false) => Some(BinLook::Dimmed),
    }
}

/// Something the job still needs, shown as a placeholder row where it will be (M2b.18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Todo {
    /// The job's machine is not in the machine library (and not inline).
    Machine,
    /// The job has no part, and an operation may need one.
    Part,
    /// The job has no setup.
    Setup,
    /// The setup has no enabled operation.
    Operation(String),
    /// The setup's program is not calculated, out of date or to verify.
    Calculate(String),
}

impl Todo {
    /// Its row's label: "To do: add an operation to top".
    pub fn label(&self) -> String {
        match self {
            Todo::Machine => format!("{TODO}choose the machine"),
            Todo::Part => format!("{TODO}import a part"),
            Todo::Setup => format!("{TODO}choose the stock and origin"),
            Todo::Operation(s) => format!("{TODO}add an operation to {s}"),
            Todo::Calculate(s) => format!("{TODO}calculate {s}"),
        }
    }

    /// The setup it belongs to, which selecting it makes the active one.
    pub fn setup(&self) -> Option<&str> {
        match self {
            Todo::Operation(s) | Todo::Calculate(s) => Some(s),
            _ => None,
        }
    }

    /// The ribbon tab where its step is done, which selecting it shows.
    pub fn tab(&self) -> Option<crate::RibbonTab> {
        match self {
            Todo::Part => Some(crate::RibbonTab::Geometry),
            Todo::Operation(_) => Some(crate::RibbonTab::Toolpaths),
            // The program bar calculates it (M2g.10), always in view.
            Todo::Machine | Todo::Setup | Todo::Calculate(_) => None,
        }
    }

    /// The node selected in its place once its step is done.
    pub fn done(&self) -> Selection {
        match self {
            Todo::Machine => Selection::Machine,
            Todo::Part => Selection::Parts,
            Todo::Setup => Selection::None,
            Todo::Operation(s) => Selection::Setup(s.clone()),
            Todo::Calculate(s) => Selection::Program(s.clone()),
        }
    }

    /// Whether `selection` is the new item whose row stands in its place while that item's
    /// editor is open (`active` is the active setup).
    fn new_item(&self, selection: &Selection, active: Option<&str>) -> bool {
        match (self, selection) {
            (Todo::Setup, Selection::NewSetup) => true,
            (Todo::Operation(s), Selection::NewOp(_)) => active == Some(s.as_str()),
            _ => false,
        }
    }
}

/// A placeholder as the tree shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoItem {
    pub todo: Todo,
    /// What to do, to follow "Next: ": "import a part".
    pub what: String,
    /// Why, or what it takes, in the hint colour: "the operations need one".
    pub why: String,
    /// Where it is done, on hovering it and in the inspector.
    pub place: String,
}

impl TodoItem {
    /// The hint of the next step: "Next: import a part".
    pub fn hint(&self) -> String {
        format!("Next: {}", self.what)
    }

    /// Its row's name while it is not the next step: "Import a part".
    pub fn name(&self) -> String {
        let mut c = self.what.chars();
        match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        }
    }

    pub(crate) fn icon(&self) -> Icon {
        match self.todo {
            Todo::Machine => Icon::Machine,
            Todo::Operation(_) => Icon::Add,
            Todo::Part => Icon::Import,
            Todo::Setup => Icon::AddSetup,
            Todo::Calculate(_) => Icon::Calculate,
        }
    }
}

/// The start of each row's label, by the node it stands for. A row's label is the start and
/// the node's id ("Setup top"), or the start alone for a group.
pub const ROW_LABELS: &[&str] = &[
    JOB,
    MACHINE,
    TODO,
    TOOLS,
    "Tool ",
    NEW_TOOL,
    "Laser ",
    NEW_LASER,
    NOT_IN_A_LIBRARY,
    PARTS,
    "Part ",
    "Setup ",
    NEW_SETUP,
    PROPERTIES_OF,
    OPERATIONS_OF,
    "Stock of ",
    "Origin of ",
    "Workholding of ",
    "Clearance of ",
    "Operation ",
    NEW_OPERATION,
    "Program of ",
];

/// The label of the properties group that holds the row labelled `label` (M2c.6), for a row
/// of a setup's properties: "Properties of top" for "Stock of top".
pub fn properties_group(label: &str) -> Option<String> {
    SetupItem::ALL.iter().find_map(|item| {
        let setup = label.strip_prefix(item.label())?.strip_prefix(" of ")?;
        Some(format!("{PROPERTIES_OF}{setup}"))
    })
}

/// Whether `label` is the label of a row of the job tree (which only selects) or of its fold
/// button (which only folds).
pub fn is_tree_label(label: &str) -> bool {
    label.starts_with(FOLD)
        || label.starts_with(UNFOLD)
        || ROW_LABELS.iter().any(|p| label.starts_with(p))
}

/// The label of the row of `node` ("Setup top"; the Job's for [`Selection::None`], M2f.3).
pub fn label(node: &Selection) -> Option<String> {
    Some(match node {
        Selection::None => JOB.to_owned(),
        Selection::Machine => MACHINE.to_owned(),
        Selection::Tools => TOOLS.to_owned(),
        Selection::Tool(id) => format!("Tool {id}"),
        Selection::NewTool => NEW_TOOL.to_owned(),
        Selection::Laser(id) => format!("Laser {id}"),
        Selection::NewLaser => NEW_LASER.to_owned(),
        Selection::ToolGroup(Some(name)) => format!("{TOOL_LIBRARY_ROW}{name}"),
        Selection::ToolGroup(None) => NOT_IN_A_LIBRARY.to_owned(),
        Selection::Parts => PARTS.to_owned(),
        Selection::Part(id) => format!("Part {id}"),
        Selection::Setup(id) => format!("Setup {id}"),
        Selection::SetupItem(id, item) => format!("{} of {id}", item.label()),
        Selection::Group(id, group) => format!("{} of {id}", group.label()),
        Selection::NewSetup => NEW_SETUP.to_owned(),
        Selection::Op(id) => format!("Operation {id}"),
        Selection::NewOp(_) => NEW_OPERATION.to_owned(),
        Selection::Program(id) => format!("Program of {id}"),
        Selection::Todo(t) => t.label(),
        // The nesting editor (M5.20) is opened from the ribbon and has no row; nor has the
        // inlay form (M5.40), opened from its carving's editor.
        Selection::Nest(_) | Selection::NewInlay(_) => return None,
    })
}

/// A node's status as a row shows it: its icon, colour and word.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub icon: Icon,
    pub color: Color32,
    pub text: String,
}

/// One row of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// How deep it is: 0 for the machine, the tools, the parts and the setups.
    pub depth: u8,
    /// A top-level node (M2c.6: the machine, the tools, the parts, a setup, a new setup),
    /// drawn as a heading.
    pub heading: bool,
    /// What selecting it selects.
    pub node: Selection,
    /// Its accessibility label ([`label`]).
    pub label: String,
    pub icon: Icon,
    /// Its name, then one key value in the hint colour.
    pub name: String,
    pub value: String,
    pub status: Option<Status>,
    /// It has rows under it, which it shows (`Some(false)`) or folds away (`Some(true)`).
    pub folded: Option<bool>,
    /// The active setup (D56: the setup every panel shows).
    pub active: bool,
    /// An operation not in the program (M2d.4, M2g.2): its row is dimmed and its switch off.
    pub off: bool,
    /// A row with an eye (an operation, a part, the stock, a group) hidden in the 3D view by
    /// it (M2g.2): its eye struck.
    pub hidden: bool,
    /// The group whose eye hides this row in the view though its own eye is open or struck
    /// ("Operations"): the row is drawn muted, and says so on hovering it.
    pub hidden_by: Option<String>,
    /// The whole text and more, on hovering it.
    pub tooltip: Option<String>,
    /// What the 3D view picked of it (M2b.6), shown under the row.
    pub picked: Option<String>,
    /// The next step (M2b.18), "Next: import a part": on its placeholder row, or on the row that
    /// stands for it while a fold or its new item's editor hides the placeholder.
    pub next: Option<String>,
}

impl Row {
    fn new(depth: u8, node: Selection, icon: Icon, name: impl Into<String>) -> Row {
        Row {
            depth,
            heading: false,
            label: label(&node).unwrap_or_default(),
            node,
            icon,
            name: name.into(),
            value: String::new(),
            status: None,
            folded: None,
            active: false,
            off: false,
            hidden: false,
            hidden_by: None,
            tooltip: None,
            picked: None,
            next: None,
        }
    }

    /// A placeholder row (M2b.18).
    fn todo(depth: u8, item: &TodoItem) -> Row {
        let mut r = Row::new(
            depth,
            Selection::Todo(item.todo.clone()),
            item.icon(),
            item.name(),
        )
        .value(&item.why);
        r.tooltip = Some(item.place.clone());
        r
    }

    /// Whether it is a placeholder row (M2b.18).
    pub fn is_todo(&self) -> bool {
        matches!(self.node, Selection::Todo(_))
    }

    fn value(mut self, value: impl Into<String>) -> Row {
        self.value = value.into();
        self
    }

    /// A top-level node's row (M2c.6).
    fn heading(mut self) -> Row {
        self.heading = true;
        self
    }

    /// What the row shows, as one text: "pocket, to -4 mm · T1, out of date"; the next step's
    /// hint where its name does not say it ("Setup top, not calculated, Next: calculate").
    pub fn text(&self) -> String {
        let mut t = self.name.clone();
        let next = self.next.as_ref().filter(|n| **n != self.name);
        for part in [
            Some(&self.value),
            self.status.as_ref().map(|s| &s.text),
            next,
        ]
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        {
            t.push_str(", ");
            t.push_str(part);
        }
        t
    }
}

/// How an operation's status looks in the tree and the inspector: its icon and colour.
pub(crate) fn status_look(status: &OpStatus) -> (Icon, Color32) {
    match status {
        OpStatus::Verified => (Icon::Verified, theme::color::OK),
        OpStatus::Failed(_) => (Icon::Error, theme::color::ERROR),
        // Not the failure: the program's row carries it (M2b.18).
        OpStatus::NotVerified(_) => (Icon::Info, theme::color::HINT),
        OpStatus::OutOfDate => (Icon::OutOfDate, theme::color::WARNING),
        OpStatus::Disabled => (Icon::Disabled, theme::color::HINT),
    }
}

/// The state of a setup's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramState {
    /// No enabled operation: nothing to calculate.
    NoOperations,
    /// Never calculated.
    NotCalculated,
    /// Calculated, and an operation's plan changed since (M2g.3).
    OutOfDate,
    /// Calculated, every operation's plan as it was, but the job changed since (an operation's
    /// feeds or the machine, where no adaptive Z-level reads them; the run order of operations
    /// that do not read the material): the
    /// program needs posting and verifying again (M2g.3).
    ToVerify,
    /// Calculated, and judged: the verdict in the same words as the Verify tab and the status
    /// bar (M2b.12, D57: never a clean pass while warnings stand).
    Judged(crate::findings::Verdict),
}

impl ProgramState {
    pub fn status(&self) -> Status {
        let s = |icon, color, text: String| Status { icon, color, text };
        match self {
            ProgramState::NoOperations => s(Icon::Info, theme::color::HINT, "no operations".into()),
            ProgramState::NotCalculated => {
                s(Icon::Info, theme::color::HINT, "not calculated".into())
            }
            ProgramState::OutOfDate => {
                s(Icon::OutOfDate, theme::color::WARNING, "out of date".into())
            }
            ProgramState::ToVerify => s(Icon::OutOfDate, theme::color::WARNING, "to verify".into()),
            ProgramState::Judged(v) => {
                let (icon, color) = match v.severity() {
                    theme::Severity::Ok => (Icon::Verified, theme::color::OK),
                    theme::Severity::Warning => (Icon::Warning, theme::color::WARNING),
                    _ => (Icon::Error, theme::color::ERROR),
                };
                s(icon, color, v.words())
            }
        }
    }
}

/// A JSON enum value's tag: `"table"`, or the key of `{ "rotary": … }`.
fn tag(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(s),
        Value::Object(m) => m.keys().next().map(String::as_str),
        _ => None,
    }
}

/// A stock's material and shape in words: "Aluminium · box 80 × 60 × 15 mm", its sizes in
/// `u` (M2c.5).
pub(crate) fn stock_text(stock: &Value, u: Units) -> String {
    let material = match &stock["material"] {
        Value::String(s) => labels::MATERIAL.text(s).to_owned(),
        Value::Null => String::new(),
        m => material_text(m),
    };
    let shape = &stock["shape"];
    let n = |v: &Value| v.as_f64();
    let size = match tag(shape) {
        Some("box") => {
            let b = &shape["box"];
            let d: Option<Vec<String>> = (0..3)
                .map(|k| Some(u.num(n(&b["max"][k])? - n(&b["min"][k])?)))
                .collect();
            match d {
                Some(d) => format!("box {} {}", d.join(" × "), u.length()),
                None => "box".to_owned(),
            }
        }
        Some("from_part") => {
            let p = &shape["from_part"];
            let part = p["part"].as_str().unwrap_or("a part");
            match n(&p["offset"]) {
                Some(o) => format!("box around {part} + {}", u.len(o)),
                None => format!("box around {part}"),
            }
        }
        Some("cylinder") => {
            let c = &shape["cylinder"];
            match (n(&c["radius"]), n(&c["length"])) {
                (Some(r), Some(l)) => {
                    format!("cylinder Ø {} × {}", u.num(2.0 * r), u.len(l))
                }
                _ => "cylinder".to_owned(),
            }
        }
        Some(t) => labels::STOCK_SHAPE.text(t).to_lowercase(),
        None => "no stock".to_owned(),
    };
    if material.is_empty() {
        size
    } else {
        format!("{material} · {size}")
    }
}

/// A setup's coordinate origin and work offset in words: "top front left corner · G54".
pub(crate) fn origin_text(wcs: &Value) -> String {
    let o = &wcs["origin"];
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let origin = match tag(o) {
        Some("stock_corner") => {
            let c = &o["stock_corner"];
            labels::corner(&s(&c["x"]), &s(&c["y"]), &s(&c["z"]))
        }
        Some("part_point") => match o["part_point"]["part"].as_str() {
            Some(p) => format!("point on {p}"),
            None => labels::ORIGIN.text("part_point").to_lowercase(),
        },
        Some(t) => labels::ORIGIN.text(t).to_lowercase(),
        None => "not chosen".to_owned(),
    };
    match wcs["register"].as_str() {
        Some(r) => format!("{origin} · {r}"),
        None => origin,
    }
}

/// What holds the stock, in words; the format's default is the table.
fn workholding_text(setup: &Value) -> String {
    let w = tag(&setup["workholding"]).unwrap_or("table");
    match crate::rotary::setup_joint(setup) {
        // The joint it turns on (M6.16): "On rotary axis A".
        Some(j) => format!("On rotary axis {j}"),
        None => labels::WORKHOLDING.text(w).to_owned(),
    }
}

/// The clearance in words: the safe height of a plane (in `u`), or the clearance's kind.
fn clearance_text(setup: &Value, u: Units) -> String {
    let c = &setup["clearance"];
    match tag(c) {
        Some("plane") | None => match c["plane"]["safe_z"].as_f64() {
            Some(z) => format!("safe Z {}", u.len(z)),
            None => "default safe height".to_owned(),
        },
        Some(t) => labels::CLEARANCE.text(t).to_owned(),
    }
}

/// An operation's one key value: its bottom and its tool's T number ("to -4 mm · T1"); its
/// kind in words first when its id does not say it, its index angle on a rotary setup ("A
/// 90°", M6.16) or its tool axis that turns as it cuts ("Wrapped around joint A", M7.17), and the slope range a raster or waterline is limited to after it ("Waterline ·
/// steeper than 45° · T1", M2g.8).
fn op_value(job: &Value, op: &Value, id: &str, kind: &str, u: Units) -> String {
    let mut parts = Vec::new();
    let words = labels::op_kind(kind);
    if !id.eq_ignore_ascii_case(kind) && !id.eq_ignore_ascii_case(&words) {
        parts.push(words);
    }
    // The index angle of an operation on a rotary setup (M6.16): "A 90°", and "A 0°" for the
    // fixed +Z there, as its editor shows it.
    if let Some(joints) = op["tool_axis"]["indexed"]["joints"].as_object() {
        for (joint, deg) in joints {
            if let Some(d) = deg.as_f64() {
                parts.push(format!("{joint} {}°", crate::rotary::deg(d)));
            }
        }
    } else if let Some(joint) = job["setups"]
        .as_array()
        .and_then(|s| {
            s.iter().find(|s| {
                s["operations"]
                    .as_array()
                    .is_some_and(|o| o.iter().any(|o| o["id"] == id))
            })
        })
        .and_then(crate::rotary::setup_joint)
        && crate::rotary::index_editable(op, joint)
    {
        parts.push(format!("{joint} 0°"));
    } else if op["tool_axis"].get("wrapped").is_some()
        || op["tool_axis"].get("simultaneous").is_some()
    {
        // A tool axis that turns as it cuts (M7.17): "Wrapped around joint A".
        parts.push(labels::tool_axis(op.get("tool_axis")));
    }
    // The slope range a raster or waterline is limited to (M2g.8): "steeper than 45°".
    if let Some(range) = labels::slope_range(op) {
        parts.push(range);
    }
    if let Some(b) = op["heights"]["bottom"].as_f64() {
        parts.push(format!("to {}", u.len(b)));
    }
    if let Some(tool) = op["tool"].as_str() {
        let number = job["tools"]
            .as_array()
            .and_then(|t| t.iter().find(|t| t["id"] == tool))
            .and_then(|t| t["tool"]["number"].as_u64());
        parts.push(match number {
            Some(n) => format!("T{n}"),
            None => tool.to_owned(),
        });
    }
    parts.join(" · ")
}

/// How many of `n` things, in words: "1 tool", "3 tools".
fn count(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

impl Shell {
    /// The state of setup `setup`'s program (the Program node, the export lock's reasons).
    pub fn program_state(&self, setup: &str) -> ProgramState {
        let Some(j) = &self.ws.job else {
            return ProgramState::NoOperations;
        };
        let Some(i) = j.setup_index(setup) else {
            return ProgramState::NoOperations;
        };
        let statuses: Vec<OpStatus> = j
            .ops(i)
            .iter()
            .filter_map(|o| self.op_status(o["id"].as_str()?))
            .filter(|s| *s != OpStatus::Disabled)
            .collect();
        if statuses.is_empty() {
            return ProgramState::NoOperations;
        }
        let Some(calc) = self.ws.calcs.get(setup) else {
            return ProgramState::NotCalculated;
        };
        if statuses.contains(&OpStatus::OutOfDate) {
            return ProgramState::OutOfDate;
        }
        if !self.calc_current(setup) {
            return ProgramState::ToVerify;
        }
        let outcome = match &calc.outcome {
            Ok(_) => Ok(()),
            Err((code, _)) => Err(code.as_str()),
        };
        ProgramState::Judged(crate::findings::Verdict::of(outcome, &calc.report))
    }

    /// What the open job still needs, in shop order (M2b.18): the first is the next step.
    /// Empty without a job, and for a job that has everything (calculated, as it is now).
    pub fn todos(&self) -> Vec<TodoItem> {
        let mut out = Vec::new();
        let Some(j) = &self.ws.job else {
            return out;
        };
        let job = &j.job;
        let item = |todo, what: &str, why: String, place: &str| TodoItem {
            todo,
            what: what.to_owned(),
            why,
            place: place.to_owned(),
        };
        // The machine: one the library knows, or an inline one.
        if let Some(id) = j.machine_id()
            && job["machine"].get("inline").is_none()
            && !self.ws.machines.iter().any(|m| m["id"] == id)
        {
            out.push(item(
                Todo::Machine,
                "choose the machine",
                format!("{id} is not in the machine library"),
                "The inspector shows the machine's choice: one machine of your library for the \
                 whole job.",
            ));
        }
        // Facing works on the stock alone: a job whose operations are all facings needs no
        // part.
        let ops: Vec<&Value> = (0..j.setups().len()).flat_map(|s| j.ops(s)).collect();
        let only_facing = !ops.is_empty() && ops.iter().all(|o| op_kind(o) == "facing");
        if j.ids("parts").is_empty() && !only_facing {
            out.push(item(
                Todo::Part,
                "import a part",
                "STL, 3MF, STEP, DXF or SVG".to_owned(),
                "The Geometry tab imports it (Import part…); a file dropped on the window is \
                 imported too.",
            ));
        }
        // A job without a setup is quiet (M2c.10): its first setup is the job's stock and
        // origin, chosen once.
        if j.setups().is_empty() {
            out.push(item(
                Todo::Setup,
                "choose the stock and origin",
                "the stock's size and material, and the coordinate origin".to_owned(),
                "The inspector shows their editor: the size and material of the stock the part \
                 is cut from, and the coordinate origin the program measures from.",
            ));
        }
        let quiet = self.quiet_setup();
        for (s, setup) in j.setups().iter().enumerate() {
            let id = setup["id"].as_str().unwrap_or_default().to_owned();
            let all = j.ops(s).len();
            let enabled = j.ops(s).iter().filter(|o| o["enabled"] != false).count();
            if enabled == 0 {
                out.push(if all == 0 {
                    item(
                        Todo::Operation(id.clone()),
                        "add an operation",
                        "Toolpaths tab".to_owned(),
                        if quiet {
                            "The Toolpaths tab adds one: choose its kind there, and its tool \
                             from the job's or from your tool library."
                        } else {
                            "The Toolpaths tab adds one to this setup: choose its kind there, and \
                             its tool from the job's or from your tool library."
                        },
                    )
                } else {
                    item(
                        Todo::Operation(id.clone()),
                        "switch on an operation",
                        format!("all {all} are switched off"),
                        if quiet {
                            "Put one of the operations in the program with the In program switch \
                             on its row, or add one in the Toolpaths tab."
                        } else {
                            "Put one of the setup's operations in the program with the In program \
                             switch on its row, or add one in the Toolpaths tab."
                        },
                    )
                });
                continue;
            }
            let why = match self.program_state(&id) {
                ProgramState::NotCalculated => "generate, post and verify",
                ProgramState::OutOfDate => "the job changed since",
                ProgramState::ToVerify => "post and verify it again",
                ProgramState::NoOperations | ProgramState::Judged(_) => continue,
            };
            // The program bar's Calculate (M2g.10), under its name.
            out.push(item(
                Todo::Calculate(id),
                "calculate",
                why.to_owned(),
                if quiet {
                    "Calculate all in the program bar under the 3D view generates, posts and \
                     verifies the program."
                } else {
                    "Calculate setup in the program bar under the 3D view generates, posts and \
                     verifies its program."
                },
            ));
        }
        out
    }

    /// A selected placeholder whose step is done gives way to the node in its place.
    pub(crate) fn settle_todo(&mut self) {
        let Selection::Todo(t) = &self.ws.selection else {
            return;
        };
        if !self.todos().iter().any(|i| i.todo == *t) {
            let done = t.done();
            self.ws.selection = done;
        }
    }

    /// An operation's status as its row and its inspector show it: a failed one names its
    /// blocking findings (M2b.18), "failed: gouge into the part (20)", or "failed: 3 kinds of
    /// blocking finding (25)".
    pub(crate) fn op_status_view(&self, id: &str) -> Option<Status> {
        let st = self.op_status(id)?;
        let (icon, color) = status_look(&st);
        let blocking = self.op_blocking(id);
        let total = blocking.iter().fold(0u64, |n, (_, k)| n.saturating_add(*k));
        let text = match (blocking.as_slice(), &st) {
            ([(code, n)], _) => {
                let title = crate::findings::kind_title(code);
                let mut c = title.chars();
                let title: String = match c.next() {
                    Some(f) => f.to_lowercase().chain(c).collect(),
                    None => title,
                };
                format!("failed: {title} ({n})")
            }
            ([], _) => st.label(),
            (kinds, _) => format!(
                "failed: {} kinds of blocking finding ({total})",
                kinds.len()
            ),
        };
        Some(Status { icon, color, text })
    }

    /// Whether the row labelled `label` is folded; a setup's properties start folded.
    fn folded(&self, label: &str) -> bool {
        let starts_folded = label.starts_with(PROPERTIES_OF);
        starts_folded != self.ws.fold_toggled.contains(label)
    }

    /// The labels of the rows above `node`'s that fold, outermost first: those that hide it
    /// while one of them is folded ("Setup top", "Operations of top" for an operation of
    /// setup top; only "Operations of top" while the setup is quiet, M2c.10).
    pub fn tree_ancestors(&self, node: &Selection) -> Vec<String> {
        let quiet = self.quiet_setup();
        let setup = |s: &str, group: Option<SetupGroup>| -> Vec<String> {
            let mut out = Vec::new();
            if !quiet {
                out.push(format!("Setup {s}"));
            }
            if let Some(g) = group {
                out.push(format!("{} of {s}", g.label()));
            }
            out
        };
        match node {
            Selection::Tool(_) | Selection::NewTool | Selection::Laser(_) | Selection::NewLaser => {
                vec![TOOLS.to_owned()]
            }
            Selection::Part(_) => vec![PARTS.to_owned()],
            Selection::SetupItem(s, _) => setup(s, Some(SetupGroup::Properties)),
            Selection::Group(s, _) | Selection::Program(s) => setup(s, None),
            Selection::Todo(Todo::Calculate(s)) => setup(s, None),
            Selection::Todo(Todo::Operation(s)) => setup(s, Some(SetupGroup::Operations)),
            Selection::Op(_) | Selection::NewInlay(_) => match node.setup(self.ws.job.as_ref()) {
                Some(s) => setup(s, Some(SetupGroup::Operations)),
                None => Vec::new(),
            },
            // A new operation goes into the active setup.
            Selection::NewOp(_) => match self.setup.as_deref() {
                Some(s) => setup(s, Some(SetupGroup::Operations)),
                None => Vec::new(),
            },
            Selection::None
            | Selection::Machine
            | Selection::Tools
            | Selection::Parts
            | Selection::Setup(_)
            | Selection::NewSetup
            | Selection::Nest(_)
            | Selection::Todo(Todo::Machine | Todo::Part | Todo::Setup) => Vec::new(),
            Selection::ToolGroup(_) => vec![TOOLS.to_owned()],
        }
    }

    /// Whether `node`'s own eye hides it in the 3D view (M2g.2); `None` for a node without
    /// an eye ([`eye_label`]).
    pub fn eye_hidden(&self, node: &Selection) -> Option<bool> {
        eye_label(node, false)?;
        Some(match node {
            Selection::Op(id) => self.ws.hidden_ops.contains(id),
            Selection::Part(id) => self.ws.hidden_parts.contains(id),
            _ => label(node).is_some_and(|l| self.ws.hidden_rows.contains(&l)),
        })
    }

    /// The name of the outermost group whose eye hides `node` in the view, whatever its own
    /// eye says ("Parts", "Operations"); `None` while no row above it is hidden. A quiet
    /// setup (M2c.10) has no row, so its eye hides nothing.
    pub fn hidden_by(&self, node: &Selection) -> Option<String> {
        self.tree_ancestors(node)
            .into_iter()
            .find(|l| self.ws.hidden_rows.contains(l))
            .map(|l| group_name(&l).to_owned())
    }

    /// Whether `node` is drawn in the 3D view as far as the eyes go: its own open and no group
    /// above it hidden.
    pub fn eye_shows(&self, node: &Selection) -> bool {
        self.eye_hidden(node) != Some(true) && self.hidden_by(node).is_none()
    }

    /// The rows above `node` unfolded, so that its row shows.
    pub(crate) fn unfold_to(&mut self, node: &Selection) {
        for label in self.tree_ancestors(node) {
            if self.folded(&label) && !self.ws.fold_toggled.remove(&label) {
                self.ws.fold_toggled.insert(label);
            }
        }
    }

    /// The rows of the job tree, top to bottom, without those of folded nodes. Empty without
    /// a job.
    pub fn tree_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let Some(j) = &self.ws.job else {
            return rows;
        };
        let job = &j.job;
        // What is missing (M2b.18), each shown in its place unless the new item's editor
        // stands there.
        let todos = self.todos();
        let todo = |t: &dyn Fn(&Todo) -> bool| -> Option<&TodoItem> {
            todos
                .iter()
                .find(|i| t(&i.todo) && !i.todo.new_item(&self.ws.selection, self.setup.as_deref()))
        };
        // A node with rows under it: folded or not, and whether to add them.
        let fold = |row: &mut Row, has: bool| -> bool {
            if !has {
                return false;
            }
            let f = self.folded(&row.label);
            row.folded = Some(f);
            !f
        };

        // The job itself (M2f.3, D62): what is selected while no other node is. Its value is
        // its name, else its file's.
        let name = job["meta"]["name"].as_str().unwrap_or_default();
        let name = if name.is_empty() {
            j.path
                .as_deref()
                .map(crate::files::file_name)
                .unwrap_or_default()
        } else {
            name
        };
        rows.push(
            Row::new(0, Selection::None, Icon::NewJob, "Job")
                .value(name)
                .heading(),
        );

        // The machine.
        let machine = j.machine_id().unwrap_or("none").to_owned();
        let inline = job["machine"].get("inline").is_some();
        let mut m = Row::new(0, Selection::Machine, Icon::Machine, "Machine")
            .value(&machine)
            .heading();
        if inline {
            m.tooltip = Some(format!("{machine} (inline in the job)"));
        }
        let choose = todo(&|t| *t == Todo::Machine);
        if choose.is_some() {
            m.status = Some(Status {
                icon: Icon::Warning,
                color: theme::color::WARNING,
                text: "not in the library".to_owned(),
            });
        }
        rows.push(m);
        if let Some(i) = choose {
            rows.push(Row::todo(1, i));
        }

        // The tools, each with its link to the user's library (M2d.8).
        let tools = job["tools"].as_array().cloned().unwrap_or_default();
        let lasers = job["lasers"].as_array().cloned().unwrap_or_default();
        let new_tool = self.ws.selection == Selection::NewTool;
        let new_laser = self.ws.selection == Selection::NewLaser;
        let value = match lasers.len() {
            0 => count(tools.len(), "tool"),
            n => format!("{}, {}", count(tools.len(), "tool"), count(n, "laser")),
        };
        let mut t = Row::new(0, Selection::Tools, Icon::Tool, "Tools")
            .value(value)
            .heading();
        let open = fold(
            &mut t,
            !tools.is_empty() || !lasers.is_empty() || new_tool || new_laser,
        );
        rows.push(t);
        if open {
            // Under the library each comes from, then those not in a library (M2i.8): the
            // job's libraries in its order, then libraries only its tools name.
            let mut groups: Vec<Option<String>> = job["libraries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(|n| Some(n.to_owned())))
                .collect();
            for tool in &tools {
                let group = tool["library"].as_str().map(str::to_owned);
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
            // "Not in a library" comes last.
            groups.sort_by_key(Option::is_none);
            for group in groups {
                let of_group: Vec<&Value> = tools
                    .iter()
                    .filter(|t| t["library"].as_str() == group.as_deref())
                    .collect();
                let node = Selection::ToolGroup(group.clone());
                let mut g = match &group {
                    Some(name) => {
                        let mut g = Row::new(1, node, Icon::Linked, name.clone());
                        if self.library(name).is_some() {
                            g.tooltip = Some(format!(
                                "Your tool library {name}: the job's tools from it are \
                                 refreshed from it when the job is opened. Click to open it \
                                 in the tool library's window."
                            ));
                        } else {
                            g.status = Some(Status {
                                icon: Icon::Warning,
                                color: theme::color::INFO,
                                text: "not on this computer".to_owned(),
                            });
                            g.tooltip = Some(format!(
                                "The tool library {name} is not on this computer: the job \
                                 plans from its own copies of the tools from it."
                            ));
                        }
                        g
                    }
                    None => {
                        let mut g = Row::new(1, node, Icon::Unlinked, NOT_IN_A_LIBRARY);
                        g.tooltip = Some(
                            "Tools that are this job's alone. Save to library in a tool's \
                             inspector keeps it for other jobs."
                                .to_owned(),
                        );
                        g
                    }
                };
                g = g.value(count(of_group.len(), "tool"));
                rows.push(g);
                for tool in of_group {
                    let id = tool["id"].as_str().unwrap_or_default();
                    let name = match tool["tool"]["number"].as_u64() {
                        Some(n) => format!("T{n} {id}"),
                        None => id.to_owned(),
                    };
                    let value = tool["tool"]["name"].as_str().unwrap_or_default();
                    let mut r =
                        Row::new(2, Selection::Tool(id.to_owned()), Icon::Tool, name).value(value);
                    let link = crate::tool_library::link_status(&self.libraries, tool);
                    // Its group says where it is from; the row says what is not as expected.
                    if !matches!(
                        link,
                        crate::tool_library::Link::From { .. }
                            | crate::tool_library::Link::NotInLibrary
                    ) {
                        r.status = Some(Status {
                            icon: link.icon(),
                            color: link.color(),
                            text: link.text(),
                        });
                    }
                    r.tooltip = Some(link.meaning(id));
                    rows.push(r);
                }
            }
            if new_tool {
                rows.push(Row::new(1, Selection::NewTool, Icon::Add, "New tool…"));
            }
            // The job's lasers (M2m.3), after its cutting tools.
            for laser in &lasers {
                let id = laser["id"].as_str().unwrap_or_default();
                let value = laser["laser"]["name"].as_str().unwrap_or_default();
                let mut r =
                    Row::new(1, Selection::Laser(id.to_owned()), Icon::LaserLine, id).value(value);
                r.tooltip = Some(format!(
                    "Laser {id} of the job: the laser operations burn with it. Its editor \
                     changes its beam and power range."
                ));
                rows.push(r);
            }
            if new_laser {
                rows.push(Row::new(1, Selection::NewLaser, Icon::Add, "New laser…"));
            }
        }

        // The parts.
        let parts = job["parts"].as_array().cloned().unwrap_or_default();
        let mut p = Row::new(0, Selection::Parts, Icon::Part, "Parts")
            .value(count(parts.len(), "part"))
            .heading();
        let open = fold(&mut p, !parts.is_empty());
        rows.push(p);
        if let Some(i) = todo(&|t| *t == Todo::Part) {
            rows.push(Row::todo(1, i));
        }
        if open {
            for part in &parts {
                let id = part["id"].as_str().unwrap_or_default();
                let format = part["source"]["format"].as_str().unwrap_or_default();
                let path = part["source"]["path"].as_str().unwrap_or_default();
                let mut r =
                    Row::new(1, Selection::Part(id.to_owned()), Icon::Part, id).value(format!(
                        "{} · {}",
                        labels::PART_FORMAT.text(format),
                        part["units_in_file"].as_str().unwrap_or("mm")
                    ));
                r.tooltip = Some(format!(
                    "{}\n{path}\nRight-click: its menu (remove, or hide it in the 3D view)",
                    labels::file_name(path)
                ));
                r.picked = self.picked_note_for_part(id);
                rows.push(r);
            }
        }

        // The setups, each a heading with its properties and its operations in two groups,
        // then its program (M2c.6). A quiet setup (M2c.10: the only one) has no row of its
        // own: its groups and its program are headings of the job, one level up.
        let quiet = self.quiet_setup();
        let (top, under_top) = if quiet { (0, 1) } else { (1, 2) };
        let group_row = |row: Row| if quiet { row.heading() } else { row };
        for (s, setup) in j.setups().iter().enumerate() {
            let id = setup["id"].as_str().unwrap_or_default().to_owned();
            if !quiet {
                let mut r = Row::new(
                    0,
                    Selection::Setup(id.clone()),
                    Icon::Setup,
                    format!("Setup {id}"),
                )
                .heading();
                r.active = self.setup.as_deref() == Some(id.as_str());
                if r.active {
                    r.tooltip = Some(format!(
                        "Setup {id} is the active setup: the 3D view, the bottom panel and new \
                         operations show and use it"
                    ));
                }
                let open = fold(&mut r, true);
                if !open {
                    // Folded, it shows what its program shows.
                    r.status = Some(self.program_state(&id).status());
                }
                rows.push(r);
                if !open {
                    continue;
                }
            }
            // Its properties: one group, folded at the start; folded, it shows the stock.
            let stock = stock_text(&setup["stock"], self.units());
            let mut g = group_row(Row::new(
                top,
                Selection::Group(id.clone(), SetupGroup::Properties),
                Icon::Stock,
                SetupGroup::Properties.label(),
            ));
            g.tooltip = Some(if quiet {
                "The stock, its coordinate origin, the workholding and the clearance, edited \
                 together"
                    .to_owned()
            } else {
                "The setup's stock, origin, workholding and clearance, edited in its editor"
                    .to_owned()
            });
            let open = fold(&mut g, true);
            if !open {
                g.value = stock.clone();
            }
            rows.push(g);
            if open {
                for item in SetupItem::ALL {
                    let (icon, value) = match item {
                        SetupItem::Stock => (Icon::Stock, stock.clone()),
                        SetupItem::Origin => (Icon::Origin, origin_text(&setup["wcs"])),
                        SetupItem::Workholding => (Icon::Workholding, workholding_text(setup)),
                        SetupItem::Clearance => {
                            (Icon::Clearance, clearance_text(setup, self.units()))
                        }
                    };
                    rows.push(
                        Row::new(
                            under_top,
                            Selection::SetupItem(id.clone(), item),
                            icon,
                            item.label(),
                        )
                        .value(value),
                    );
                }
            }
            // Its operations: a group of their own, with the new operation's row and the
            // placeholder for one.
            let ops = j.ops(s);
            let mut under = Vec::new();
            for op in ops {
                let op_id = op["id"].as_str().unwrap_or_default();
                let kind = op_kind(op);
                let mut r = Row::new(
                    under_top,
                    Selection::Op(op_id.to_owned()),
                    kind_icon(&kind),
                    op_id,
                )
                .value(op_value(job, op, op_id, &kind, self.units()));
                r.status = self.op_status_view(op_id);
                r.off = op["enabled"] == false;
                // What a status means where its word does not say it (M2d.3), under the status
                // line of the tooltip; the inspector shows no status (the owner's testing).
                let meaning = match self.op_status(op_id) {
                    Some(OpStatus::Disabled) => Some(OP_DISABLED),
                    Some(OpStatus::NotVerified(_)) => Some(OP_NOT_VERIFIED),
                    _ => None,
                };
                r.tooltip = Some(format!(
                    "{}{}\nRight-click: its menu (remove, hide, switch, move, or show it alone \
                     in the 3D view)",
                    meaning.map(|m| format!("{m}\n")).unwrap_or_default(),
                    labels::op_name(op_id, &kind)
                ));
                r.picked = self.picked_note_for_op(op_id);
                under.push(r);
            }
            if let Selection::NewOp(kind) = &self.ws.selection
                && self.setup.as_deref() == Some(id.as_str())
            {
                under.push(Row::new(
                    under_top,
                    self.ws.selection.clone(),
                    kind_icon(kind),
                    format!("New {}…", labels::op_kind(kind).to_lowercase()),
                ));
            }
            if let Some(i) = todo(&|t| *t == Todo::Operation(id.clone())) {
                under.push(Row::todo(under_top, i));
            }
            let mut g = group_row(
                Row::new(
                    top,
                    Selection::Group(id.clone(), SetupGroup::Operations),
                    Icon::Operation,
                    SetupGroup::Operations.label(),
                )
                .value(count(ops.len(), "operation")),
            );
            g.tooltip = Some(if quiet {
                "The job's operations, in the order they run".to_owned()
            } else {
                "The setup's operations, in the order they run".to_owned()
            });
            let open = fold(&mut g, !under.is_empty());
            rows.push(g);
            if open {
                rows.extend(under);
            }
            // Its program, after both groups: the result of the whole setup.
            let lines: usize = self
                .program_files(&id)
                .iter()
                .map(|(_, text)| text.lines().count())
                .sum();
            let state = self.program_state(&id);
            let value = match (&state, lines) {
                (ProgramState::Judged(_) | ProgramState::OutOfDate | ProgramState::ToVerify, n)
                    if n > 0 =>
                {
                    count(n, "line")
                }
                _ => String::new(),
            };
            let mut r = group_row(
                Row::new(
                    top,
                    Selection::Program(id.clone()),
                    Icon::Program,
                    "Program",
                )
                .value(value),
            );
            r.status = Some(state.status());
            rows.push(r);
            if let Some(i) = todo(&|t| *t == Todo::Calculate(id.clone())) {
                rows.push(Row::todo(under_top, i));
            }
        }
        if self.ws.selection == Selection::NewSetup {
            // The first setup of a job is its stock and origin (M2c.10).
            let name = if quiet {
                "Properties…"
            } else {
                "New setup…"
            };
            rows.push(Row::new(0, Selection::NewSetup, Icon::AddSetup, name).heading());
        }
        if let Some(i) = todo(&|t| *t == Todo::Setup) {
            rows.push(Row::todo(0, i));
        }
        // The eyes (M2g.2): each row's own, and the group above it that hides it in the view.
        for r in &mut rows {
            if let Some(hidden) = self.eye_hidden(&r.node) {
                r.hidden = hidden;
                r.hidden_by = self.hidden_by(&r.node);
            }
        }
        // The next step: its placeholder, or the row standing for it (M2b.18).
        if let Some(first) = todos.first() {
            let stand_in = |r: &Row| {
                r.node == Selection::Todo(first.todo.clone())
                    || first.todo.new_item(&r.node, self.setup.as_deref())
            };
            // Hidden by a fold: the folded row above it (the setup, or its operations).
            let above = self.tree_ancestors(&Selection::Todo(first.todo.clone()));
            let folded = |r: &Row| r.folded == Some(true) && above.contains(&r.label);
            let at = rows
                .iter()
                .position(stand_in)
                .or_else(|| rows.iter().position(folded));
            if let Some(r) = at.and_then(|k| rows.get_mut(k)) {
                if r.is_todo() {
                    r.name = first.hint();
                }
                r.next = Some(first.hint());
            }
        }
        rows
    }

    /// The left panel: the job tree.
    pub(crate) fn left_ui(&mut self, ui: &mut Ui) {
        // The heading and its collapse button are the panel's (`Shell::side_header`, M2b.9).
        if self.ws.job.is_none() {
            theme::label(ui, "No job open: create or open one in the Job tab");
            return;
        }
        // A placeholder whose step was done gives way to the node in its place (M2b.18), and a
        // quiet setup's node to its properties (M2c.10).
        self.settle_todo();
        self.settle_quiet();
        // A node selected from elsewhere (Locate, a pick in the 3D view, a ribbon button, a
        // new item) unfolds the rows above it (M2c.6) and is scrolled into view once.
        let reveal = self.ws.tree_shown != self.ws.selection;
        if reveal {
            let node = self.ws.selection.clone();
            self.unfold_to(&node);
        }
        self.ws.tree_shown = self.ws.selection.clone();
        let rows = self.tree_rows();
        // One Tab stop (M2b.24): the selected row takes the keyboard focus, or the first row
        // while none is selected; the arrow keys move from there.
        let focus_at = rows.iter().position(|r| self.row_selected(r)).unwrap_or(0);
        let focus_id = rows.get(focus_at).map(|r| row_id(&r.label));
        self.ws.tree_focus = focus_id;
        let mut select = None;
        let mut open_library = None;
        let mut toggle = None;
        // The rows' menus (M2f.5, [`crate::context_menu`]), opened after the rows are drawn.
        let mut menus: Vec<(egui::Response, Selection)> = Vec::new();
        // The run order (M2c.7): the operation removed with its bin, or dropped in a new place.
        let mut remove = None;
        let mut switch = None;
        let mut hide = None;
        let mut drop = None;
        // An operation's row dragged to a new place hides the bins (M2c.7); a drag anywhere
        // else (orbiting or panning the 3D view, a scroll bar, a splitter) leaves them. Any
        // drag at all hid them before, so they vanished while the view moved (the owner's
        // testing).
        let dragging = ui
            .ctx()
            .dragged_id()
            .is_some_and(|d| rows.iter().any(|r| row_id(&r.label) == d));
        let order = order_hint(ui.ctx());
        // The empty space (M2c.11): the whole panel under the rows, registered before them so
        // that a row, its chevron and the scroll bar take the clicks on them. Not a Tab stop.
        let space = ui.interact(
            ui.available_rect_before_wrap(),
            egui::Id::unique("pathcraft_tree_space"),
            egui::Sense::CLICK,
        );
        space.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tree, true, SPACE));
        let mut nothing = space.clicked();
        egui::ScrollArea::vertical()
            .id_salt("tree_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut rects = Vec::with_capacity(rows.len());
                // The operation dragged, and whether it was dropped in this frame.
                let mut dragged = None;
                for (i, row) in rows.iter().enumerate() {
                    if i > 0 && row.depth == 0 {
                        heading_gap(ui);
                    }
                    let selected = self.row_selected(row);
                    let look = RowLook {
                        selected,
                        focusable: i == focus_at,
                        dragging,
                        order: &order,
                    };
                    let RowEvents {
                        clicked,
                        fold: folded,
                        remove: removed,
                        switch: switched,
                        hide: hidden,
                        response,
                    } = row_ui(ui, row, &look);
                    if hidden {
                        hide = Some(row.node.clone());
                    }
                    rects.push(response.rect);
                    if removed {
                        remove = Some(row.node.clone());
                    }
                    if has_menu(&row.node) {
                        menus.push((response.clone(), row.node.clone()));
                    }
                    if let Selection::Op(op) = &row.node {
                        if response.drag_stopped() {
                            dragged = Some((op.clone(), true));
                        } else if response.dragged() {
                            dragged = Some((op.clone(), false));
                        }
                        if switched {
                            switch = Some(op.clone());
                        }
                    }
                    if selected && reveal {
                        let top = ui.cursor().top() - ROW_HEIGHT - 1.0;
                        let at = egui::pos2(ui.min_rect().left(), top);
                        ui.scroll_to_rect(
                            egui::Rect::from_min_size(at, egui::vec2(1.0, ROW_HEIGHT)),
                            None,
                        );
                    }
                    if clicked {
                        select = Some(row.node.clone());
                        // A library's row opens the library's window when it is pressed (a
                        // click, or Enter on the focused row; M2i.8); walking the tree with
                        // the arrow keys only selects.
                        if let Selection::ToolGroup(Some(name)) = &row.node {
                            open_library = Some(name.clone());
                        }
                    }
                    if folded {
                        toggle = Some(row.label.clone());
                    }
                    if let Some(note) = &row.picked {
                        picked_note(ui, row.depth, note);
                    }
                }
                if let Some((op, dropped)) = dragged {
                    let pointer = ui.ctx().pointer_interact_pos();
                    let target = self.drop_target(&rows, &rects, &op, pointer);
                    if dropped {
                        drop = target
                            .and_then(|(from, gap, _)| move_index(from, gap))
                            .map(|to| (op, to));
                    } else if let Some((_, _, line)) = target {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        drop_line(ui, line);
                    } else {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                    }
                }
            });
        // The keyboard, while the tree has the focus (M2b.24).
        if let Some(id) = focus_id {
            if std::mem::take(&mut self.ws.tree_take_focus) {
                ui.memory_mut(|m| m.request_focus(id));
            }
            if ui.memory(|m| m.has_focus(id))
                && let Some(key) = tree_key(ui, id)
            {
                match tree_move(&rows, focus_at, key) {
                    TreeMove::Select(i) => {
                        if let Some(r) = rows.get(i) {
                            select = Some(r.node.clone());
                            ui.memory_mut(|m| m.request_focus(row_id(&r.label)));
                        }
                    }
                    TreeMove::Toggle(label) => toggle = Some(label),
                    TreeMove::Inspect => {
                        if let Some(r) = rows.get(focus_at) {
                            select = Some(r.node.clone());
                        }
                        self.ws.focus_inspector = true;
                    }
                    TreeMove::Deselect => {
                        // Escape also leaves the tree (M2b.24), as egui's own Escape would.
                        nothing = true;
                        ui.memory_mut(|m| m.surrender_focus(id));
                    }
                    TreeMove::Stay => {}
                }
            }
        }
        if let Some(label) = toggle
            && !self.ws.fold_toggled.remove(&label)
        {
            self.ws.fold_toggled.insert(label);
        }
        if let Some(node) = select
            && node != self.ws.selection
        {
            self.select(node);
        } else if nothing {
            self.select_nothing();
        }
        if let Some(name) = open_library {
            self.open_library_at(&name);
        }
        // A row's menu (M2f.5): the node's actions from their homes ([`Shell::node_menu`]).
        for (response, node) in menus {
            response.context_menu(|ui| self.node_menu(ui, &node));
        }
        if let Some(node) = remove {
            self.remove_node(&node);
        } else if let Some(op) = switch {
            self.switch_operation(&op);
        } else if let Some(node) = hide {
            self.hide_node(&node);
        } else if let Some((op, to)) = drop {
            self.move_operation(&op, to);
            let node = Selection::Op(op);
            if node != self.ws.selection {
                self.select(node);
            }
        }
    }

    /// Where the operation `op` being dragged would be dropped with the pointer at `pointer`
    /// (M2c.7): its place in its setup's run order, the gap among that setup's operation rows
    /// the pointer is at ([`drop_gap`], over `rects`, the rows' rectangles as drawn), and the
    /// line that shows it; `None` outside its setup's operations.
    fn drop_target(
        &self,
        rows: &[Row],
        rects: &[egui::Rect],
        op: &str,
        pointer: Option<egui::Pos2>,
    ) -> Option<(usize, usize, [egui::Pos2; 2])> {
        let j = self.ws.job.as_ref()?;
        let (s, from) = j.find_op(op)?;
        let spans: Vec<egui::Rect> = rows
            .iter()
            .zip(rects)
            .filter(|(r, _)| match &r.node {
                Selection::Op(id) => j.find_op(id).is_some_and(|(t, _)| t == s),
                _ => false,
            })
            .map(|(r, rect)| {
                let left = rect.left() + theme::space::XS + f32::from(r.depth) * INDENT;
                egui::Rect::from_x_y_ranges(left..=rect.right(), rect.y_range())
            })
            .collect();
        // Every operation of the setup has its row, in run order.
        if spans.len() != j.ops(s).len() {
            return None;
        }
        let gap = drop_gap(&spans, pointer?)?;
        let y = match (spans.get(gap), spans.last()) {
            (Some(r), _) => r.top() - 0.5,
            (None, Some(r)) => r.bottom() + 0.5,
            (None, None) => return None,
        };
        let x = spans.first().map(|r| r.x_range())?;
        Some((from, gap, [egui::pos2(x.min, y), egui::pos2(x.max, y)]))
    }

    /// The row labelled `label`, if the tree shows it.
    pub fn tree_row(&self, label: &str) -> Option<Row> {
        self.tree_rows().into_iter().find(|r| r.label == label)
    }

    /// The label of the selected node's row (for `ui.state` and tests): the Job's while no
    /// other node is (M2f.3); `None` without a job open.
    pub fn selected_node(&self) -> Option<String> {
        self.ws.job.as_ref()?;
        label(&self.ws.selection)
    }

    /// Whether `row` shows as selected: its node is the selection.
    fn row_selected(&self, row: &Row) -> bool {
        row.node == self.ws.selection
    }
}

/// Where a dragged operation goes among its setup's operation rows (M2c.7), `spans` in run
/// order: the gap at the pointer `at`, 0 before the first row and `spans.len()` after the last,
/// counted by the rows whose middle is above it; `None` outside the rows, more than half a row
/// above the first or below the last, or beside them.
pub fn drop_gap(spans: &[egui::Rect], at: egui::Pos2) -> Option<usize> {
    let (first, last) = (spans.first()?, spans.last()?);
    let zone =
        egui::Rect::from_min_max(first.min, last.max).expand2(egui::vec2(0.0, ROW_HEIGHT / 2.0));
    if !zone.contains(at) {
        return None;
    }
    Some(spans.iter().filter(|r| r.center().y < at.y).count())
}

/// The index `op.move` takes for the operation at `from` dropped into `gap` ([`drop_gap`]):
/// counted without the operation, as the command counts; `None` where it already is.
pub fn move_index(from: usize, gap: usize) -> Option<usize> {
    let to = if gap > from { gap - 1 } else { gap };
    (to != from).then_some(to)
}

/// What an operation's row says of its run order (M2c.7): dragged, or the keys.
fn order_hint(ctx: &egui::Context) -> String {
    let key = |label| crate::actions::shortcut_text(ctx, label).unwrap_or_default();
    format!(
        "Drag it up or down to change the run order, or press {} and {}",
        key(MOVE_UP),
        key(MOVE_DOWN)
    )
}

/// The line between two rows where a dragged operation goes (M2c.7), in the accent, with a dot
/// at its start.
fn drop_line(ui: &Ui, [from, to]: [egui::Pos2; 2]) {
    let painter = ui.painter();
    let stroke = egui::Stroke::new(2.0, theme::color::ACCENT_STROKE);
    painter.line_segment([from, to], stroke);
    painter.circle_filled(from, 3.0, theme::color::ACCENT_STROKE);
}

/// Whether `node`'s row has a menu (M2f.5, [`crate::context_menu`]): the nodes whose actions
/// have homes elsewhere.
fn has_menu(node: &Selection) -> bool {
    matches!(
        node,
        Selection::None
            | Selection::Op(_)
            | Selection::Tool(_)
            | Selection::Laser(_)
            | Selection::Part(_)
            | Selection::Setup(_)
            | Selection::Tools
            | Selection::Parts
            | Selection::Group(_, crate::workspace::SetupGroup::Operations)
            | Selection::Program(_)
    )
}

/// The widget id of the row labelled `label`: the same in every frame, so that the keyboard
/// focus can move to a row before it is drawn.
pub fn row_id(label: &str) -> egui::Id {
    egui::Id::unique(("pathcraft_tree_row", label))
}

/// A key the tree answers while one of its rows has the focus (M2b.24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
}

/// What a [`TreeKey`] does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeMove {
    /// Select the row at this index, and move the focus there.
    Select(usize),
    /// Fold or unfold the row with this label.
    Toggle(String),
    /// Show the row's node in the inspector and move the focus to the inspector's first
    /// field or button.
    Inspect,
    /// Select the Job (M2c.11, M2f.3), the inspector showing its editor, and leave the tree.
    Deselect,
    Stay,
}

/// What `key` does with the row at `at` focused: Up and Down move to the row before or after,
/// Home and End to the first and the last; Right unfolds a folded row and moves into an
/// unfolded one, Left folds an unfolded row and moves out of any other to its parent; Enter
/// opens it in the inspector; Escape selects nothing (M2c.11) and leaves the tree.
pub fn tree_move(rows: &[Row], at: usize, key: TreeKey) -> TreeMove {
    let Some(row) = rows.get(at) else {
        return TreeMove::Stay;
    };
    let last = rows.len().saturating_sub(1);
    match key {
        TreeKey::Up if at > 0 => TreeMove::Select(at - 1),
        TreeKey::Down if at < last => TreeMove::Select(at + 1),
        TreeKey::Home if at > 0 => TreeMove::Select(0),
        TreeKey::End if at < last => TreeMove::Select(last),
        TreeKey::Right => match row.folded {
            Some(true) => TreeMove::Toggle(row.label.clone()),
            Some(false) if rows.get(at + 1).is_some_and(|r| r.depth > row.depth) => {
                TreeMove::Select(at + 1)
            }
            _ => TreeMove::Stay,
        },
        TreeKey::Left => match row.folded {
            Some(false) => TreeMove::Toggle(row.label.clone()),
            _ => rows
                .get(..at)
                .and_then(|before| before.iter().rposition(|r| r.depth < row.depth))
                .map_or(TreeMove::Stay, TreeMove::Select),
        },
        TreeKey::Enter => TreeMove::Inspect,
        TreeKey::Escape => TreeMove::Deselect,
        _ => TreeMove::Stay,
    }
}

/// The tree's key pressed this frame while the row `id` has the focus, taken from the input so
/// that nothing else sees it: the arrows (which egui would otherwise use to move the focus to
/// the nearest widget), Home, End, Enter (which would reach the inspector's field the focus
/// moves to) and Escape (with which egui would take the focus away).
fn tree_key(ui: &Ui, id: egui::Id) -> Option<TreeKey> {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                tab: false,
                escape: true,
            },
        );
    });
    use egui::Key;
    let keys = [
        (Key::ArrowUp, TreeKey::Up),
        (Key::ArrowDown, TreeKey::Down),
        (Key::ArrowLeft, TreeKey::Left),
        (Key::ArrowRight, TreeKey::Right),
        (Key::Home, TreeKey::Home),
        (Key::End, TreeKey::End),
        (Key::Enter, TreeKey::Enter),
        (Key::Escape, TreeKey::Escape),
    ];
    let key = ui.input_mut(|i| {
        keys.iter()
            .find(|(k, _)| i.consume_key(egui::Modifiers::NONE, *k))
            .map(|(_, t)| *t)
    });
    if key.is_some() {
        // The tree moved the focus itself: egui's own move by the arrows is cancelled.
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    key
}

/// How a row is drawn: whether it is selected, takes the keyboard focus, whether something is
/// being dragged (an operation's bin hides then, M2c.7), and the run order's hint for an
/// operation's tooltip ([`order_hint`]).
struct RowLook<'a> {
    selected: bool,
    focusable: bool,
    dragging: bool,
    order: &'a str,
}

/// What a row did this frame: clicked, its chevron clicked, its bin clicked (M2c.7), its
/// *In program* switch clicked (M2d.4, M2g.2), its eye clicked (M2g.2), and the row's response
/// (a row has its node's menu, M2f.5, and an operation's is dragged, M2c.7).
struct RowEvents {
    clicked: bool,
    fold: bool,
    remove: bool,
    switch: bool,
    hide: bool,
    response: egui::Response,
}

/// Draws one row: the fold chevron, the icon, the name and value cut to the room left, the
/// status at the right end; on an operation's row its *In program* switch, its eye and its bin
/// after them, on a part's its eye and its bin, on the stock's and a group's its eye (M2g.2:
/// the switch and the eye always; a row hidden by its group muted), the bin
/// always but during a drag, dimmed until the row is hovered or selected (M2g.4; its place is
/// kept, so the eye never moves under the pointer). A switched-off operation's row is dimmed.
/// Only the row that takes the keyboard focus (`focusable`) is in the Tab order; its chevron,
/// switch, eye and bin never are (Left and Right fold, P switches, H hides, Delete removes). An
/// operation's row senses a drag (M2c.7).
fn row_ui(ui: &mut Ui, row: &Row, look: &RowLook<'_>) -> RowEvents {
    let selected = look.selected;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::hover());
    let op = match &row.node {
        Selection::Op(id) => Some(id.as_str()),
        _ => None,
    };
    let sense = match (look.focusable, op.is_some()) {
        (true, true) => egui::Sense::click_and_drag(),
        (true, false) => egui::Sense::click(),
        (false, true) => egui::Sense::CLICK | egui::Sense::DRAG,
        (false, false) => egui::Sense::CLICK,
    };
    let response = ui.interact(rect, row_id(&row.label), sense);
    // Its label names the node; its value is what the row shows (name, value, status).
    let label = row.label.clone();
    let shown = row.text();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label);
        info.current_text_value = Some(shown.clone());
        info
    });
    let indent = rect.left() + theme::space::XS + f32::from(row.depth) * INDENT;
    let chevron = egui::Rect::from_min_size(
        egui::pos2(indent, rect.top()),
        egui::vec2(theme::size::ICON, ROW_HEIGHT),
    );
    let mut folded_clicked = false;
    // The chevron is painted after the row's background, which would cover it on a selected or
    // hovered row.
    let mut fold_icon = None;
    if let Some(folded) = row.folded {
        let id = response.id.with("fold");
        let r = ui.interact(chevron, id, egui::Sense::CLICK);
        let text = format!("{}{}", if folded { UNFOLD } else { FOLD }, row.label);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
        folded_clicked = r.clicked();
        let icon = if folded {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        let color = if r.hovered() {
            theme::color::TEXT
        } else {
            theme::color::HINT
        };
        fold_icon = Some((icon, color));
    }
    // A row's bin (M2c.7, M2f.2, M2g.4): always there but during a drag, dimmed until its row
    // is hovered or selected ([`bin_look`]).
    let removable = bin_of(&row.node);
    let bin_shown = bin_look(look.dragging, selected || ui.rect_contains_pointer(rect));
    let bin = removable.filter(|_| bin_shown.is_some());
    let bin_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - theme::space::XS - BIN / 2.0, rect.center().y),
        egui::Vec2::splat(BIN),
    );
    let mut remove = false;
    let mut bin_hovered = false;
    // The eye of an operation's or a part's row (M2g.2), left of the bin's place with room
    // between them (M2g.4), and an operation's *In program* switch left of the eye (M2d.4):
    // they show a state, so they are always there.
    let eye_rect = bin_rect.translate(egui::vec2(-(BIN + BIN_GAP), 0.0));
    let switch_rect = egui::Rect::from_center_size(
        egui::pos2(
            eye_rect.left() - theme::space::XS - SWITCH_W / 2.0,
            rect.center().y,
        ),
        egui::vec2(SWITCH_W, SWITCH_H),
    );
    let eye = eye_label(&row.node, row.hidden);
    let mut hide = false;
    let mut eye_hovered = false;
    if let Some((start, name, kind)) = &eye {
        let r = ui.interact(eye_rect, response.id.with("eye"), egui::Sense::CLICK);
        let text = format!("{start}{name}");
        let shown = !row.hidden;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, shown, &text));
        hide = r.clicked();
        eye_hovered = r.hovered();
        let what = match (kind, row.hidden) {
            (EyeKind::Op, false) => {
                "Hides its toolpath in the 3D view; the job and its program stay as they are"
            }
            (EyeKind::Op, true) => "Hidden in the 3D view: click to show its toolpath again",
            (EyeKind::Part, false) => "Hides the part in the 3D view; the job stays as it is",
            (EyeKind::Part, true) => "Hidden in the 3D view: click to show the part again",
            (EyeKind::Stock, false) => "Hides the stock in the 3D view; the job stays as it is",
            (EyeKind::Stock, true) => "Hidden in the 3D view: click to show the stock again",
            (EyeKind::Group, false) => {
                "Hides everything under it in the 3D view; each row keeps its own eye, and \
                 showing the group again shows what was shown before"
            }
            (EyeKind::Group, true) => {
                "Hidden in the 3D view with everything under it: click to show again what \
                 their own eyes show"
            }
        };
        let what = crate::actions::with_shortcut(ui.ctx(), what, start);
        let by = match &row.hidden_by {
            Some(g) => format!("\nHidden by {g}"),
            None => String::new(),
        };
        r.on_hover_text(format!("{text}{by}\n{what}\nView only: no undo step"));
    }
    let mut switch = false;
    let mut switch_hovered = false;
    if let Some(id) = op {
        let r = ui.interact(switch_rect, response.id.with("switch"), egui::Sense::CLICK);
        let start = if row.off { SWITCH_ON_OP } else { SWITCH_OFF_OP };
        let text = format!("{start}{id}");
        let on = !row.off;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &text));
        switch = r.clicked();
        switch_hovered = r.hovered();
        let what = if row.off {
            "In program: off. The next calculation leaves it out of the program. Click to put it \
             in again"
        } else {
            "In program: on. Switch it off to keep it in the job without cutting it: the next \
             calculation leaves it out of the program (export asks to recalculate first)"
        };
        let what = crate::actions::with_shortcut(ui.ctx(), what, start);
        let runs = crate::actions::tooltip(&text).unwrap_or_default();
        r.on_hover_text(format!("{text}\n{what}\n{runs}"));
    }
    if let Some((start, id, what)) = bin {
        let r = ui.interact(bin_rect, response.id.with("bin"), egui::Sense::CLICK);
        let text = format!("{start}{id}");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
        remove = r.clicked();
        bin_hovered = r.hovered();
        let what = crate::actions::with_shortcut(ui.ctx(), what, start);
        let runs = crate::actions::tooltip(&text).unwrap_or_default();
        r.on_hover_text(format!("{text}\n{what}\n{runs}"));
    }
    let clicked = response.clicked() && !folded_clicked && !remove && !switch && !hide;
    let events = |response| RowEvents {
        clicked,
        fold: folded_clicked,
        remove,
        switch,
        hide,
        response,
    };
    if !ui.is_rect_visible(rect) {
        return events(response);
    }
    let painter = ui.painter();
    let fill = if selected {
        Some(theme::color::SELECTION)
    } else if response.hovered()
        || bin_hovered
        || eye_hovered
        || switch_hovered
        || response.dragged()
    {
        Some(theme::color::GROUP)
    } else {
        None
    };
    if let Some(f) = fill {
        painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), f);
    }
    if selected {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, theme::color::SELECTION_STROKE),
            egui::StrokeKind::Inside,
        );
    }
    if row.next.is_some() {
        // The next step (M2b.18): outlined in the accent.
        painter.rect_stroke(
            rect.shrink(0.5),
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, theme::color::ACCENT_STROKE),
            egui::StrokeKind::Inside,
        );
    }
    if row.active {
        // The active setup: an accent bar along the row's left edge.
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, ROW_HEIGHT));
        painter.rect_filled(
            bar,
            egui::CornerRadius::same(1),
            theme::color::ACCENT_STROKE,
        );
    }
    if let Some((icon, color)) = fold_icon {
        let sq = egui::Rect::from_center_size(chevron.center(), egui::Vec2::splat(10.0));
        icon.paint(painter, sq, color);
    }
    let icon_at = chevron.right() + theme::space::XS;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(icon_at + theme::size::ICON / 2.0, rect.center().y),
        egui::Vec2::splat(theme::size::ICON),
    );
    // A placeholder is quieter than a node, the next one in the accent (M2b.18).
    let todo = row.is_todo();
    let icon_color = if row.off || row.hidden_by.is_some() {
        // Switched off (M2d.4), or hidden by a group's eye: dimmed.
        theme::color::HINT
    } else if row.active || selected || (todo && row.next.is_some()) {
        theme::color::ACCENT_HIGHLIGHT
    } else if todo {
        theme::color::HINT
    } else {
        theme::color::LABEL
    };
    row.icon.paint(painter, icon_rect, icon_color);
    // The status as a badge on the row's icon (the owner's testing): its own glyph (a check,
    // a clock, a slashed circle, a cross, an i, a triangle) in its colour, so that the shape
    // tells it without the colour (WCAG 1.4.1). Its words are in the tooltip and the row's
    // accessible value ([`Row::text`]), not in the row.
    if let Some(st) = &row.status {
        paint_badge(painter, icon_rect, st);
    }
    let text_left = icon_rect.right() + theme::space::S;
    let mut right = rect.right() - theme::space::XS;
    if eye.is_some() {
        // The eye, open or struck, the bin's place after it (M2g.2).
        if eye_hovered {
            painter.rect_filled(
                eye_rect,
                egui::CornerRadius::same(theme::RADIUS),
                theme::color::GROUP_STROKE,
            );
        }
        let color = if eye_hovered {
            theme::color::TEXT
        } else if row.hidden_by.is_some() {
            // Hidden by its group: its own state still shown, muted.
            theme::color::HINT.gamma_multiply(BIN_DIM)
        } else if row.hidden {
            theme::color::HINT
        } else {
            theme::color::LABEL
        };
        let icon = egui::Rect::from_center_size(
            eye_rect.center(),
            egui::Vec2::splat(theme::size::ICON - 2.0),
        );
        let eye = if row.hidden {
            Icon::Hidden
        } else {
            Icon::Shown
        };
        eye.paint(painter, icon, color);
        right = eye_rect.left() - theme::space::XS;
    } else if removable.is_some() {
        // The bin's place, kept while it is hidden so that the status never moves.
        right = bin_rect.left() - theme::space::XS;
    }
    if op.is_some() {
        // The *In program* switch (M2d.4, M2g.2): a track with its knob at the right while on.
        paint_switch(painter, switch_rect, !row.off, switch_hovered);
        right = switch_rect.left() - theme::space::XS;
    }
    if bin.is_some() {
        // The bin at the right end, the status before it.
        if bin_hovered {
            painter.rect_filled(
                bin_rect,
                egui::CornerRadius::same(theme::RADIUS),
                theme::color::GROUP_STROKE,
            );
        }
        let color = match (bin_hovered, bin_shown) {
            (true, _) => theme::color::TEXT,
            (false, Some(BinLook::Full)) => theme::color::LABEL,
            _ => theme::color::HINT.gamma_multiply(BIN_DIM),
        };
        let icon = egui::Rect::from_center_size(
            bin_rect.center(),
            egui::Vec2::splat(theme::size::ICON - 2.0),
        );
        Icon::Remove.paint(painter, icon, color);
    }
    // The name and the value take the row up to its controls: the status is a badge on the
    // icon.
    let text_right = right;
    // The name, then the value in the hint colour, cut together to the room left.
    let name_color = if row.off || row.hidden_by.is_some() {
        theme::color::HINT
    } else if todo && row.next.is_some() {
        theme::color::ACCENT_HIGHLIGHT
    } else if todo {
        theme::color::LABEL
    } else if selected || row.active || row.heading {
        theme::color::HEADING
    } else {
        theme::color::TEXT
    };
    let mut job = egui::text::LayoutJob::default();
    // A heading (M2c.6) in the title size.
    let size = if row.heading {
        theme::size::TITLE
    } else {
        theme::size::BODY
    };
    let font = egui::FontId::proportional(size);
    job.append(
        &row.name,
        0.0,
        egui::TextFormat::simple(font.clone(), name_color),
    );
    if !row.value.is_empty() {
        job.append(
            &row.value,
            theme::space::S,
            egui::TextFormat::simple(
                egui::FontId::proportional(theme::size::SMALL + 1.0),
                theme::color::HINT,
            ),
        );
    }
    job.wrap.max_width = (text_right - text_left).max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let elided = galley.elided;
    let pos = egui::pos2(text_left, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, name_color);
    // On hovering it: the whole text where it was cut, and what the row tells besides.
    let mut tip = Vec::new();
    if let Some(g) = &row.hidden_by {
        tip.push(format!("Hidden by {g}"));
    }
    if elided {
        tip.push(format!("{} {}", row.name, row.value));
    }
    if let Some(st) = &row.status {
        tip.push(format!("Status: {}", st.text));
    }
    if let Some(n) = row.next.as_ref().filter(|n| **n != row.name) {
        tip.push(n.clone());
    }
    if let Some(t) = &row.tooltip {
        tip.push(t.clone());
    }
    if op.is_some() {
        tip.push(look.order.to_owned());
    }
    let response = if tip.is_empty() || bin_hovered || eye_hovered || switch_hovered {
        response
    } else {
        response.on_hover_text(tip.join("\n"))
    };
    events(response)
}

/// The side of a status badge on a row's icon (points).
pub(crate) const BADGE: f32 = 10.0;

/// Status `st` as a badge over the bottom right corner of a row's icon at `icon`: its glyph in
/// its colour on a disc of the panel's colour, which parts it from the icon under it in the
/// light and the dark theme alike.
fn paint_badge(painter: &egui::Painter, icon: egui::Rect, st: &Status) {
    let center = icon.right_bottom() - egui::vec2(BADGE / 2.0 - 2.0, BADGE / 2.0 - 2.0);
    painter.circle_filled(center, BADGE / 2.0 + 1.0, theme::color::PANEL);
    let glyph = egui::Rect::from_center_size(center, egui::Vec2::splat(BADGE));
    st.icon.paint(painter, glyph, st.color);
}

/// An *In program* switch (M2g.2) in `rect`: a rounded track, filled in the accent while `on`
/// with the knob at the right, an outline with the knob at the left while off.
pub(crate) fn paint_switch(painter: &egui::Painter, rect: egui::Rect, on: bool, hovered: bool) {
    let radius = egui::CornerRadius::same((rect.height() / 2.0) as u8);
    let (fill, knob) = if on {
        (theme::color::ACCENT_STROKE, theme::color::TEXT)
    } else {
        (theme::color::GROUP, theme::color::HINT)
    };
    painter.rect_filled(rect, radius, fill);
    let edge = if hovered {
        theme::color::TEXT
    } else {
        theme::color::GROUP_STROKE
    };
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let r = rect.height() / 2.0 - 2.0;
    let x = if on {
        rect.right() - r - 2.0
    } else {
        rect.left() + r + 2.0
    };
    painter.circle_filled(egui::pos2(x, rect.center().y), r, knob);
}

/// The room above a heading but the first (M2c.6): a gap with a thin line across it.
fn heading_gap(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HEADING_GAP), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().hline(
            rect.x_range().shrink(theme::space::XS),
            y,
            egui::Stroke::new(1.0, theme::color::GROUP_STROKE),
        );
    }
}

/// What the 3D view picked of a row's item (M2b.6), under the row in the accent colour.
fn picked_note(ui: &mut Ui, depth: u8, note: &str) {
    ui.horizontal(|ui| {
        ui.add_space(f32::from(depth.saturating_add(1)) * INDENT + theme::size::ICON);
        theme::icon_text(ui, Icon::ViewIso, theme::color::ACCENT_HIGHLIGHT, note);
    });
}

#[cfg(test)]
mod eye_tests;
#[cfg(test)]
mod group_tests;
#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod quiet_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod todo_tests;
