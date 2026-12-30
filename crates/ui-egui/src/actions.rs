//! Every action of the shell that reaches the engine, and the registry commands it runs
//! (architecture §9.1: every action is a registry command; no command is UI-only).
//!
//! The ribbon names a button's commands in its tooltip from this table, and the test
//! `every_ui_action_maps_to_a_registry_id` clicks every entry and checks that it runs exactly
//! these commands, through the shell's [`crate::Dispatch`] and nothing else.

/// One thing a user does that runs registry commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    /// The accessibility label of the widget the user clicks or chooses in (a button, or a
    /// combo box for a choice).
    pub label: &'static str,
    /// The commands it runs, in order. Besides them, the shell reads back what changed
    /// ([`READS`]).
    pub commands: &'static [&'static str],
    /// Run only after the first command failed with `verification_failed`: `job.run` hands out
    /// no report of a failing program, `sim.render_png` reports on it (§9.1, M2.5), and
    /// `sim.stock` reads the failing program for the 3D view (M2b.13).
    pub on_failure: &'static [&'static str],
    /// Run in place of the last of `commands` when the operation applied has a tool of the
    /// user's tool library (M2b.18): one `job.edit` copies the tool into the job and adds or
    /// changes the operation, one undo step.
    pub with_library_tool: &'static [&'static str],
    /// Run first when the action has to open a playback of a program the oracle passed (as
    /// Simulate does); not when one is open, nor for a failing program, which plays from what
    /// Calculate read (M2b.13).
    pub to_open: &'static [&'static str],
}

const fn act(label: &'static str, commands: &'static [&'static str]) -> Action {
    Action {
        label,
        commands,
        on_failure: &[],
        with_library_tool: &[],
        to_open: &[],
    }
}

/// An editor's apply of an operation (M2b.18): `job.edit` in place of `command` with a tool
/// of the user's library.
const fn op_apply(label: &'static str, commands: &'static [&'static str]) -> Action {
    Action {
        label,
        commands,
        on_failure: &[],
        with_library_tool: &["job.edit"],
        to_open: &[],
    }
}

const fn calculate(label: &'static str) -> Action {
    Action {
        label,
        commands: &["job.run"],
        on_failure: &["sim.render_png", "sim.stock"],
        with_library_tool: &[],
        to_open: &[],
    }
}

/// *Locate* into playback (M2b.13): the stock at the finding's step ([`FOLLOW`]), after
/// `sim.stock` when it opens a playback of a passing program.
const fn locate(label: &'static str) -> Action {
    Action {
        label,
        commands: &[FOLLOW],
        on_failure: &[],
        with_library_tool: &[],
        to_open: &["sim.stock"],
    }
}

/// Every action that runs a command.
pub const ACTIONS: &[Action] = &[
    // Ribbon, Job tab: the native dialogs (M2b.5) pick the path, nothing else; no path is
    // typed (M2c.9).
    act("New job", &["job.new"]),
    act("Open…", &["job.open"]),
    act("Save", &["job.save"]),
    act("Save as…", &["job.save"]),
    act(crate::ribbon::CLOSE_JOB, &["job.close"]),
    act("Undo", &["job.undo"]),
    act("Redo", &["job.redo"]),
    // Ribbon, Geometry tab: the file is read and hashed, then added to the job.
    act("Import part…", &["part.import", "job.edit"]),
    // The part inspector's *Replace file…* (M2n.3): the dialog picks the part's new file, one
    // `part.replace` reads it and keeps the job's references, one undo step.
    act(crate::replace_file::REPLACE_FILE, &["part.replace"]),
    // The Arrange group (M2e.6): the selected part turned or mirrored in the selected setup's
    // workpiece frame, one `part.transform` each, one undo step. *Lay flat* opens a mode
    // ([`OPENERS`]) whose click on a face runs it ([`GESTURES`]).
    act(crate::arrange::TURN_X, &["part.transform"]),
    act(crate::arrange::TURN_Y, &["part.transform"]),
    act(crate::arrange::TURN_Z, &["part.transform"]),
    act(crate::arrange::MIRROR_X, &["part.transform"]),
    act(crate::arrange::MIRROR_Y, &["part.transform"]),
    // *Move / turn*'s banner (M2e.7): the drags of the handles so far as one `part.transform`
    // (the turns, then the move), one undo step. The drags themselves run nothing.
    act(crate::move_turn::DONE, &["part.transform"]),
    // The Nest group (M5.20): the nesting editor's *Nest* packs copies of the parts onto the
    // active setup's stock and stores their placements, one `job.nest`, one undo step.
    act(crate::nest::APPLY, &["job.nest"]),
    // The program bar (M2g.10): the selected setup's program calculated (with two or more
    // setups; with one, *Calculate all* is its Calculate), every setup's, and exported. A
    // program out of date asks first (D61, M2b.23): the click runs nothing, the prompt's
    // *Recalculate* runs the calculation and the export. The run order is the job tree's
    // (M2c.7): [`ROWS`], [`GESTURES`].
    calculate(crate::program_bar::CALCULATE_SETUP),
    calculate(crate::program_bar::CALCULATE_ALL),
    act(crate::program_bar::EXPORT, &["job.run"]),
    // *Send to machine* (M2k.1, D148), in the ribbon and the Program's inspector: the program
    // written as Export writes it, `job.run` with a file in the cache folder, then the user's
    // G-code sender started with it, which is no command and is reachable from no command,
    // MCP tool or control-channel method. Out of date, it asks first as Export does (D61).
    act(crate::send::SEND, &["job.run"]),
    // The "Program out of date – recalculate?" prompt (D61): `job.run` calculates the setup,
    // then `job.run` with the output file exports what the oracle passed; a calculation that
    // fails verification exports nothing and reads its findings as Calculate does.
    calculate(crate::export::RECALCULATE),
    // The prompt for an operation's outer contours in place of its regions, offered with
    // `crossing_curves` (issue 467, `crate::crossings`): one `job.edit` of its selection.
    act(crate::crossings::CHANGE, &["job.edit"]),
    // A setup judged against a fixed model that fails with gouges (M2l.13): its `verify_part`
    // removed in one `job.edit`.
    act(crate::bottom_panel::JUDGE_AGAINST_DRAWING, &["job.edit"]),
    // The start screen, while no job is open (M2b.5): an imported part starts a new job.
    act("Start a new job", &["job.new"]),
    act("Open a job…", &["job.open"]),
    act("Import a part…", &["part.import", "job.new", "job.edit"]),
    // The inspector, editing the node selected in the job tree (M2b.17). An editor checks the
    // job its edit would leave with the job validator before it sends the edit (M2b.4); a
    // problem stops it there. The machine's node: its choice. The job's own (the Job
    // node, M2c.9, M2f.3): its name.
    act("Machine", &["job.edit"]),
    act(crate::editors::APPLY_JOB, &["job.validate", "job.edit"]),
    act("Add the setup", &["job.validate", "job.edit"]),
    act("Apply setup", &["job.validate", "job.edit"]),
    // The same for the job's one setup, shown as the job's properties (M2c.10): its first
    // setup's editor and its own.
    act(
        crate::editors::ADD_PROPERTIES,
        &["job.validate", "job.edit"],
    ),
    act(
        crate::editors::APPLY_PROPERTIES,
        &["job.validate", "job.edit"],
    ),
    op_apply("Add the operation", &["job.validate", "op.add"]),
    op_apply("Apply operation", &["job.validate", "op.update"]),
    act("Apply part", &["job.validate", "job.edit"]),
    // The inlay form's *Add the plug* (M5.40, `crate::inlay`): the job as it would be checked,
    // then the mirrored part, the plug's setup and the plug in one `job.edit`.
    act(
        crate::editors::inlay_form::ADD,
        &["job.validate", "job.edit"],
    ),
    // The part inspector's *Align with stock* (M2h.9): the part's anchor onto the same point of
    // the stock's box, one `part.transform` of a `place` step, one undo step.
    act(crate::align::ALIGN_WITH_STOCK, &["part.transform"]),
    // The part's anchor (D87, M2g.15): the point its Position is typed for, one `job.edit` of
    // the part's `anchor`; it never moves the part. Reading where it is runs
    // [`crate::anchor::POSE`].
    act(crate::anchor::GRID[0][0], &["job.edit"]),
    act(crate::anchor::GRID[0][1], &["job.edit"]),
    act(crate::anchor::GRID[0][2], &["job.edit"]),
    act(crate::anchor::GRID[1][0], &["job.edit"]),
    act(crate::anchor::GRID[1][1], &["job.edit"]),
    act(crate::anchor::GRID[1][2], &["job.edit"]),
    act(crate::anchor::GRID[2][0], &["job.edit"]),
    act(crate::anchor::GRID[2][1], &["job.edit"]),
    act(crate::anchor::GRID[2][2], &["job.edit"]),
    act(crate::anchor::LEVELS[0], &["job.edit"]),
    act(crate::anchor::LEVELS[1], &["job.edit"]),
    act(crate::anchor::LEVELS[2], &["job.edit"]),
    act(crate::anchor::FILE_ZERO, &["job.edit"]),
    act(crate::anchor::PAGE, &["job.edit"]),
    // A tool of the job.
    act("Add the tool", &["job.validate", "job.edit"]),
    act("Apply tool", &["job.validate", "job.edit"]),
    // A laser of the job (M2m.3), as a tool: checked, then one `job.edit` (a rename reads
    // `job.references` first).
    act(
        crate::editors::lasers::ADD_THE_LASER,
        &["job.validate", "job.edit"],
    ),
    act(
        crate::editors::lasers::APPLY_LASER,
        &["job.validate", "job.edit"],
    ),
    // The user's tool library (M2b.25), managed in its window (M2d.8): a library tool copied
    // into the job; a job tool not in the library saved to it, which the engine checks before
    // the shell stores it in its settings and links the job tool to it (M2i.7). A tool from a
    // library made the job's alone: one `job.edit` that Undo takes back.
    act("Add to job", &["job.edit"]),
    act("Save to library", &["tools.check", "job.edit"]),
    // The library window's own (M2i.5): the tool shown applied, duplicated, or deleted after
    // the prompt (*Delete library tool* opens it, [`OPENERS`]); the edits applied before
    // PathCraft closes. Each checks the library before it is stored.
    act(crate::tool_library::edit::APPLY, &["tools.check"]),
    // The Preferences' *Add library* (M2i.9): the new library's file, checked first.
    act(crate::prefs::groups::ADD_LIBRARY, &["tools.check"]),
    act(crate::tool_library::edit::DUPLICATE, &["tools.check"]),
    act(crate::tool_library::edit::CONFIRM_DELETE, &["tools.check"]),
    act(crate::tool_library::edit::APPLY_EDITS, &["tools.check"]),
    act(crate::tool_library::DETACH, &["job.edit"]),
    // The machine editors (M2n.1, `crate::machine_library`): the job's library machine put
    // into the job, and its fields applied as every editor's are; the job's machine, or the
    // machine shown in the machine library's window, checked, stored in the settings and
    // handed to the session, which the shell then lists again.
    act(crate::machine_library::EDIT_IN_JOB, &["job.edit"]),
    act(
        crate::machine_library::APPLY_INLINE,
        &["job.validate", "job.edit"],
    ),
    act(
        crate::machine_library::SAVE_TO_LIBRARY,
        &["machine.check", "machine.add", "machine.list"],
    ),
    act(
        crate::machine_library::APPLY,
        &["machine.check", "machine.add", "machine.list"],
    ),
    // Over a machine of the user's own, *Save machine to library* asks first (it reads that
    // machine, `machine_library::GET`); the prompt's *Replace library machine* stores the
    // job's machine. *Remove the machine*, after its prompt, sets the machine's file aside
    // in the settings and takes the machine out of the session.
    act(
        crate::machine_library::REPLACE,
        &["machine.check", "machine.add", "machine.list"],
    ),
    act(
        crate::machine_library::CONFIRM_REMOVE,
        &["machine.remove", "machine.list"],
    ),
    // An operation's feeds saved as its library tool's preset for the stock material (M2d.9),
    // after the prompt (*Save feeds to library* opens it, [`OPENERS`]); the job is unchanged.
    act(crate::editors::CONFIRM_SAVE_FEEDS, &["tools.check"]),
    // Library files (M2d.7): the dialog picks the file; an import reads and checks it, then
    // stores the merged library at once, or after the prompt's answer when tools of the file
    // clash with the user's (its Cancel imports nothing and runs nothing); an export writes
    // the library through the engine's host. A library tool's T number is checked and stored
    // as every change of the library.
    act(crate::tool_library::IMPORT, &["tools.load", "tools.check"]),
    act(crate::tool_library::KEEP_MINE, &["tools.check"]),
    act(crate::tool_library::TAKE_THEIRS, &["tools.check"]),
    act(crate::tool_library::KEEP_BOTH, &["tools.check"]),
    act(crate::tool_library::EXPORT, &["tools.save"]),
    // The program bar's Simulate opens the 3D view's playback (M2.6, M2g.10).
    act(crate::view3d::SIMULATE, &["sim.stock"]),
    // Locate on an oracle finding, in the Verify tab or as a message's *Show in 3D view*:
    // playback paused at the finding's step (M2b.13), started as Simulate starts it for a
    // passing program (a failing one plays from what Calculate read), with the stock there.
    locate("Locate"),
    locate(crate::messages::SHOW_PLACE),
    // The prompt before unsaved edits are replaced (M2b.14): *Save changes* runs `job.save`
    // (or *Save as…*'s dialog) and then what was asked for, *Don't save* runs that with
    // `discard: true`: a new job, a job opened, a drop that opens one and imports parts
    // into it, or the job closed.
    act(
        crate::basics::SAVE_CHANGES,
        &[
            "job.save",
            "job.new",
            "job.open",
            "part.import",
            "job.edit",
            "job.close",
        ],
    ),
    act(
        crate::basics::DONT_SAVE,
        &[
            "job.new",
            "job.open",
            "part.import",
            "job.edit",
            "job.close",
        ],
    ),
    // The 3D view's empty states (M2b.10): the same as the ribbon's Import part….
    act(crate::empty_state::IMPORT, &["part.import", "job.edit"]),
    // The recovery prompt after a crash (M2i.10): the autosaved job opens, unsaved, for its
    // file.
    act(crate::autosave::RECOVER, &["job.open"]),
];

/// Buttons whose label ends in data, by the prefix of their label: the rows of the start
/// screen and the *Open recent* menu (M2b.5; the rest is the file,
/// [`crate::files::recent_label`]): a recent job opens, a recent part is imported into the
/// open job or a new one, an example job opens; and the bin on an operation's row
/// in the job tree (M2c.7, *Remove operation pocket*), which removes it with no question (Undo
/// brings it back), as the bins on a tool's, a part's and a setup's rows do (M2f.2, D62: the
/// job tree deletes, with one `job.edit` each), and the *In program* switch beside it (M2d.4,
/// M2g.2: *Switch off operation pocket*, *Switch on operation pocket*), which switches it off or
/// on with one `op.update` of its `enabled`, as the switch in its inspector does.
pub const ROWS: &[Action] = &[
    act(crate::job_tree::REMOVE_OP, &["op.remove"]),
    act(crate::job_tree::REMOVE_TOOL, &["job.edit"]),
    act(crate::job_tree::REMOVE_LASER, &["job.edit"]),
    // A laser of the user's tool library copied into the job (M2m.3): "Copy laser diode from
    // My tools".
    act(crate::editors::lasers::COPY_LIBRARY_LASER, &["job.edit"]),
    act(crate::job_tree::REMOVE_PART, &["job.edit"]),
    act(crate::job_tree::REMOVE_SETUP, &["job.edit"]),
    act(crate::job_tree::SWITCH_OFF_OP, &["op.update"]),
    act(crate::job_tree::SWITCH_ON_OP, &["op.update"]),
    act(crate::files::RECENT_JOB, &["job.open"]),
    act(
        crate::files::RECENT_PART,
        &["part.import", "job.new", "job.edit"],
    ),
    act(crate::files::EXAMPLE, &["job.open"]),
    // A row of *Lay flat*'s list of faces (M2h.8): one `part.transform` that turns that face
    // down, as a click on it in the 3D view does.
    act(crate::lay_flat::LAY_FACE, &["part.transform"]),
];

/// Files dropped onto the window (M2b.5), no button: a job file opens; a part is imported into
/// the open job, or into a new one. The UI tests drop them by these names.
pub const DROPS: &[Action] = &[
    act("Drop a job file", &["job.open"]),
    act("Drop a part file", &["part.import", "job.new", "job.edit"]),
];

/// What the pointer and the keys do without a button (M2c.7): an operation's row dragged to
/// another place among its setup's operations in the job tree, and *Alt+Up* and *Alt+Down* on
/// the selected operation; each one `op.move` with its new place, one undo step. The UI tests
/// do them by these names.
pub const GESTURES: &[Action] = &[
    act(crate::job_tree::DRAG_OP, &["op.move"]),
    act(crate::job_tree::MOVE_UP, &["op.move"]),
    act(crate::job_tree::MOVE_DOWN, &["op.move"]),
    // A click on a face of the part in *Lay flat*'s mode (M2e.6): one `part.transform` that
    // turns the face down.
    act(crate::lay_flat::CLICK_FACE, &["part.transform"]),
];

/// The playback bar's controls (M2.6, M2b.22): they move the step shown or change what is
/// drawn, and run nothing themselves. While a playback is open the shell brings the stock to the
/// step shown with [`FOLLOW`], whichever control or the clock moved it.
/// The bar's timeline and its speed are no buttons; they run nothing either.
pub const PLAYBACK: &[&str] = &[
    "Start",
    "Back",
    "Play",
    "Pause",
    crate::view3d::playback::FORWARD,
    "End",
    "Simulated stock",
    "Close playback",
];

/// The stock at the step a playback shows: `sim.advance` from the stock the view has, run by the
/// shell each frame while playing and when a control moves the step (M2e.2), one entry of the
/// Commands tab for a run of calls (`crate::COLLAPSED`). It changes nothing but the engine's
/// cache of the playback.
pub const FOLLOW: &str = "sim.advance";

/// Buttons that open an editor or a prompt and run nothing themselves, with the action that
/// applies it.
pub const OPENERS: &[(&str, &str)] = &[
    ("Add setup", "Add the setup"),
    // The machine library's *Remove machine* opens its prompt (M2n.1).
    (
        crate::machine_library::REMOVE,
        crate::machine_library::CONFIRM_REMOVE,
    ),
    // The 3D view's empty state for a job without a setup (M2b.10), as Add setup: the job's
    // first setup, its properties (M2c.10).
    (
        crate::empty_state::ADD_SETUP,
        crate::editors::ADD_PROPERTIES,
    ),
    ("Add facing", "Add the operation"),
    ("Add profile", "Add the operation"),
    ("Add pocket", "Add the operation"),
    ("Add adaptive clearing", "Add the operation"),
    ("Add chamfer", "Add the operation"),
    ("Add drill", "Add the operation"),
    ("Add thread milling", "Add the operation"),
    ("Add engraving", "Add the operation"),
    ("Add V-carving", "Add the operation"),
    ("Add Z-level roughing", "Add the operation"),
    ("Add raster finishing", "Add the operation"),
    ("Add waterline", "Add the operation"),
    ("Add laser line", "Add the operation"),
    ("Add laser fill", "Add the operation"),
    // The Job tab's Tools group (M2b.17): the new tool's editor in the inspector.
    ("Add tool", "Add the tool"),
    // The Arrange group's *Lay flat* (M2e.6): the mode in the 3D view; a click on a face of
    // the part applies it.
    (crate::arrange::LAY_FLAT, crate::lay_flat::CLICK_FACE),
    // The Arrange group's *Align* (M2h.9): the part's inspector, at *Align with stock*.
    (crate::align::ALIGN, crate::align::ALIGN_WITH_STOCK),
    // The Arrange group's *Move / turn* (M2e.7): the handles in the 3D view; *Done* applies
    // what they were dragged to.
    (crate::move_turn::MOVE_TURN, crate::move_turn::DONE),
    // A flat-bottom V-carving's floor pockets (M5.8): the new pocket's editor, filled in.
    (
        crate::editors::floor_clearing::CLEARING,
        "Add the operation",
    ),
    (crate::editors::floor_clearing::CORNERS, "Add the operation"),
    // A flat-bottom V-carving's *Make an inlay plug…* (M5.40): the inlay form.
    (crate::inlay::MAKE_PLUG, crate::editors::inlay_form::ADD),
    // The Nest group's *Nest parts…* (M5.20): the nesting editor in the inspector.
    (crate::nest::NEST, crate::nest::APPLY),
    // The library window's *Delete library tool* (M2i.5): the prompt, since the library is
    // outside the job's undo.
    (
        crate::tool_library::edit::DELETE,
        crate::tool_library::edit::CONFIRM_DELETE,
    ),
    // An operation's *Save to library* of its feeds (M2d.9): the prompt, for the same reason.
    (
        crate::editors::SAVE_FEEDS,
        crate::editors::CONFIRM_SAVE_FEEDS,
    ),
];

/// Buttons that run no command: they cancel an editor, move the 3D view, acknowledge a finding,
/// show what a message points at, clear the messages or show them from the toast, copy text, or
/// are egui's window controls. Tabs ([`crate::RibbonTab`], [`crate::BottomTab`]), the rows of
/// the job tree and their fold buttons ([`crate::job_tree::is_tree_label`], M2b.17: a row only
/// selects its node) and the rows of lists (G-code lines and files, which select) run none
/// either. The job tree's placeholder rows (M2b.18) only navigate: they are in
/// [`LOCAL_PREFIXES`].
pub const LOCAL: &[&str] = &[
    // An editor's *Close* (M2g.5): a new item's drops it, an existing item's selects
    // nothing; with changes not applied yet it asks first, and the prompt's *Discard* and
    // *Keep editing* send nothing (its *Apply* is the editor's own apply button, by name).
    // *Reset all* and the reset arrows beside changed fields are in [`LOCAL_PREFIXES`].
    "Close new operation",
    "Close new setup",
    crate::editors::inlay_form::CLOSE,
    // A plug's *Show the pocket* (M5.40): selects the pocket.
    crate::inlay::SHOW_POCKET,
    crate::editors::CLOSE_NEW_PROPERTIES,
    crate::editors::CLOSE_NEW_TOOL,
    // A laser (M2m.3): *Add laser head* opens a new laser's editor, which its *Close* drops.
    crate::editors::lasers::ADD_LASER,
    crate::editors::lasers::CLOSE_NEW_LASER,
    "Close laser",
    "Close operation",
    "Close setup",
    "Close properties",
    "Close part",
    "Close tool",
    crate::editors::DISCARD,
    crate::editors::KEEP_EDITING,
    // The PCB board preset in the stock editor (M5.9, `crate::pcb`): its folded section and
    // *Use PCB board*, which fills the stock's fields; the editor's Apply sends them.
    crate::pcb::PCB_BOARD,
    crate::pcb::USE_PCB_BOARD,
    // *Fit to part* under the stock's sizes (M2h.7): it fills the sizes and the placement from
    // the part's box and its margin; the editor's Apply sends them.
    crate::form::FIT_TO_PART,
    // The view cube's menu (M2g.12): the isometric view, the whole scene fitted (its key F,
    // or a double-click on the canvas), the selection fitted; it opens with *View options*.
    crate::view3d::VIEW_OPTIONS,
    crate::view3d::ISOMETRIC,
    crate::view3d::FIT_ALL,
    crate::view3d::FIT_SELECTION,
    // The view cube's arrows (M2g.12): 90° turns about Z and tilts.
    crate::view3d::TURN_LEFT,
    crate::view3d::TURN_RIGHT,
    crate::view3d::TILT_UP,
    crate::view3d::TILT_DOWN,
    // The view cube's faces and its top front right corner (M2g.11): the names and keys of the
    // standard views before it; its other faces, edges and corners are [`VIEW_CUBE`].
    "Top",
    "Front",
    "Right",
    "Iso",
    // The geometry mode's chips (M2c.12, `crate::geometry_mode`): which kinds a click and the
    // hover pick while an operation's geometry is chosen; the mode's state, no command.
    crate::view3d::filter::PickKind::Circle.name(),
    crate::view3d::filter::PickKind::Contour.name(),
    // The 3D view's Operations shown in a menu (M2b.21, M2f.5): that operation alone, or all;
    // a mask in the view, no command. (The legend's choice of the same is a combo box, no
    // button.)
    crate::view3d::SHOW_ONLY_OP,
    crate::view3d::SHOW_ALL_OPS,
    // The overlay's Cancel over the job tree while a long command runs (M2e.9): it asks the
    // dispatcher to stop the command, whose `cancelled` then changes nothing; no command runs.
    crate::busy::CANCEL,
    "Acknowledge",
    "Copy",
    "Copy MCP",
    "Copy all",
    // The Job tab's menu of recent files (its rows are `ROWS`), and emptying that list, which
    // changes only the settings store (M2b.5).
    "Open recent",
    "Clear recent files",
    "Clear messages",
    "Show messages",
    // A message's one button and its folded details (M2b.11): they show what it points at
    // (as *Locate* does) or copy the details.
    crate::messages::SHOW_FIELD,
    crate::messages::SHOW_MACHINE,
    crate::messages::SHOW_LINE,
    crate::messages::SHOW_FINDINGS,
    crate::messages::COPY_DETAILS,
    crate::messages::DETAILS,
    // A `select_outer_curves` message's button opens the prompt that shows the change; the
    // prompt's *Keep the selection* closes it. Neither sends anything (`crate::crossings`).
    crate::crossings::SELECT_OUTER,
    crate::crossings::KEEP,
    // A click into the job tree's empty space selects the Job, and the inspector shows the
    // job's own editor (M2c.11, M2f.3); so does a click on the 3D view's canvas that picks
    // nothing, which is no button.
    crate::job_tree::SPACE,
    // The machine library's window (M2n.1): opened from the Machine node's inspector (it
    // reads the dialects on offer and the machine it shows, `machine_library::DIALECTS` and
    // `GET`), closed with its button; a machine of the user's own started blank or from the
    // one shown, and the form put back. Its rows and the axis buttons are in
    // [`LOCAL_PREFIXES`].
    crate::machine_library::OPEN,
    crate::machine_library::CLOSE,
    crate::machine_library::NEW,
    crate::machine_library::DUPLICATE,
    crate::machine_library::RESET,
    // The answers of the machine prompts that change nothing.
    crate::machine_library::KEEP,
    crate::machine_library::KEEP_LIBRARY,
    "Close machine",
    // The tool library window (M2i.5): opened from the Job tab and the new tool editor,
    // closed with its button; its rows show a library tool ([`LOCAL_PREFIXES`]).
    crate::tool_library::OPEN,
    crate::tool_library::FROM_LIBRARY,
    crate::tool_library::CLOSE,
    // The library window (M2i.5): *Add library tool* shows the kinds; the delete prompt's
    // *Keep the library tool*; the answers before PathCraft closes that apply nothing.
    // egui's close button of the library window, which is a window of its own.
    "Close window",
    crate::tool_library::edit::ADD,
    crate::tool_library::edit::CANCEL_DELETE,
    crate::tool_library::edit::DROP_EDITS,
    crate::tool_library::edit::STAY_OPEN,
    // An operation's *Load from library* (M2d.9) puts its library tool's preset into the
    // editor's fields, which *Apply operation* sends; the feeds prompt's Cancel saves nothing.
    crate::editors::LOAD_FEEDS,
    crate::editors::CANCEL_SAVE_FEEDS,
    // The chip-load helper (M2l.19): its prompt, its *Use the estimate* that puts the feed into
    // the editor's fields, which *Apply operation* sends, and its *Close*.
    crate::editors::chip_load::OPEN,
    crate::editors::chip_load::USE,
    crate::editors::chip_load::CLOSE,
    // The Program node's buttons that show the bottom panel's G-code and Verify tabs
    // (M2b.17).
    crate::editors::SHOW_GCODE,
    crate::editors::SHOW_REPORT,
    // An editor's collapsed section of the fields most jobs leave at their defaults (M2b.1),
    // one per editor (M2b.4).
    "Advanced operation fields",
    "Advanced setup fields",
    "Advanced part fields",
    "Advanced tool fields",
    "Advanced machine fields",
    "Advanced laser fields",
    // A tool's list of feed presets (M2b.4): an item added to the form; *Apply tool* sends it.
    "Add preset",
    // A setup's list of fixtures (M2l.6): an item added to the form; *Apply setup* sends it.
    "Add fixture",
    "Hide",
    "Show",
    // Empties the 3D view's selection (M2b.6); picking itself is a click on the canvas, no
    // button, and runs nothing.
    crate::selection::CLEAR_PICKS,
    // Choosing an operation's contours in the 3D view (M2d.1): *Select geometry* starts the
    // mode, *Done* puts the choice into the editor's form (its *Apply* sends it), *Cancel*
    // keeps the form as it was. A click on a contour in the mode is no button and runs nothing.
    crate::geometry_mode::SELECT_GEOMETRY,
    crate::geometry_mode::DONE,
    crate::geometry_mode::CANCEL,
    // *All faces like this* (M2m.15) adds faces to the mode's choice; *Done* puts it in the form.
    crate::geometry_mode::LIKE_THIS,
    // *Lay flat*'s banner (M2e.6): Cancel (or Escape) ends the mode; a click on anything but a
    // face of the part runs nothing.
    crate::lay_flat::CANCEL,
    // *Move / turn*'s banner (M2e.7): Cancel (or Escape) ends the mode and sends nothing.
    crate::move_turn::CANCEL,
    // The nesting editor's *Close* (M5.20): nothing is sent.
    crate::nest::CLOSE,
    // The unsaved edits prompt's Cancel (M2b.14): the job stays as it is; the same label in
    // the "Program out of date" prompt (D61, M2b.23) exports nothing.
    crate::basics::CANCEL,
    // The export toast (M2b.23): *Show folder* asks the front end's file manager to show the
    // folder of the files written, a host action outside the registry like the file dialog;
    // *Dismiss* closes the toast.
    crate::export::SHOW_FOLDER,
    crate::export::DISMISS,
    // The 3D view's empty states (M2b.10): they show the Toolpaths tab or the Messages tab.
    crate::empty_state::CHOOSE_OPERATION,
    crate::empty_state::ERROR,
    // The panels' collapse and expand buttons, and the strips of the collapsed side panels
    // (M2b.9): they change the layout and the settings store only.
    crate::panels::COLLAPSE_TREE,
    crate::panels::EXPAND_TREE,
    crate::panels::COLLAPSE_INSPECTOR,
    crate::panels::EXPAND_INSPECTOR,
    crate::panels::COLLAPSE_BOTTOM,
    crate::panels::EXPAND_BOTTOM,
    // The Preferences (M2c.4): the Job tab's button opens the dialog; its buttons change the
    // preferences and the settings store only (*New job* then runs its `job.new` with the
    // default machine, a new setup its `job.edit` with the default material). Its choices and
    // its checkbox are no buttons and run nothing either.
    crate::prefs::PREFERENCES,
    crate::prefs::APPLY,
    crate::prefs::CANCEL,
    crate::prefs::CHOOSE_JOBS,
    crate::prefs::CLEAR_JOBS,
    crate::prefs::CHOOSE_PARTS,
    crate::prefs::CLEAR_PARTS,
    // The Preferences in groups (M2i.9): removing a library sets its file aside, the folders
    // show in the file manager; no command runs.
    crate::prefs::groups::REMOVE_CONFIRM,
    crate::prefs::groups::REMOVE_KEEP,
    crate::prefs::groups::OPEN_LIBRARY_FOLDER,
    crate::prefs::groups::OPEN_CONFIG_FOLDER,
    // The recovery prompt (M2i.10): *Discard* removes the autosave file, *Later* keeps it;
    // neither runs a command.
    crate::autosave::DISCARD,
    crate::autosave::LATER,
];

/// Buttons that run no command, by the start of their label: a list item's removal in a form
/// (`Remove preset 2`), which *Apply tool* sends, the job tree's placeholder rows (M2b.18,
/// `To do: import a part`), which select where their step is done (an editor in the
/// inspector, a ribbon tab) and run nothing; and a row of the tool library window (M2d.8,
/// `Library tool flat6.35`), which shows that tool beside the list.
pub const LOCAL_PREFIXES: &[&str] = &[
    // The machine library's rows show a machine (M2n.1); the axis buttons of a machine's form
    // add or take away a rotary axis in the form, which its apply sends.
    crate::machine_library::ROW,
    crate::machine_library::ADD_ROTARY,
    crate::machine_library::REMOVE_AXIS,
    // The eye on a row of the job tree (M2g.2): it hides an operation's toolpath, a part, the
    // stock or a group in the 3D view, view state with no command and no undo step.
    crate::job_tree::HIDE_OP,
    crate::job_tree::SHOW_OP,
    crate::job_tree::HIDE_PART,
    crate::job_tree::SHOW_PART,
    crate::job_tree::HIDE_STOCK,
    crate::job_tree::SHOW_STOCK,
    crate::job_tree::HIDE_PARTS,
    crate::job_tree::SHOW_PARTS,
    crate::job_tree::HIDE_OPERATIONS,
    crate::job_tree::SHOW_OPERATIONS,
    crate::job_tree::HIDE_PROPERTIES,
    crate::job_tree::SHOW_PROPERTIES,
    crate::job_tree::HIDE_SETUP,
    crate::job_tree::SHOW_SETUP,
    // The 3D view's colour key (M2i.2): a class's entry hides or shows those moves, and the
    // key folds to one chip; view state with no command and no undo step.
    crate::view3d::KEY_HIDE,
    crate::view3d::KEY_SHOW,
    crate::view3d::KEY_FOLD,
    crate::view3d::KEY_UNFOLD,
    "Remove preset ",
    "Remove fixture ",
    // An editor's *Reset all* ("Reset all: operation") and the reset arrow of a changed field
    // ("Reset Step down", M2g.5): the form's fields back to their last applied values.
    "Reset ",
    crate::job_tree::TODO,
    // The program bar's state (M2g.10): a verdict shows the Verify tab, a failed calculation
    // the Messages tab.
    crate::program_bar::VERIFIED,
    crate::program_bar::VERIFICATION_FAILED,
    crate::program_bar::CALCULATION_FAILED,
    crate::tool_library::TOOL_ROW,
    // The library window (M2i.5): a kind under *Add library tool* starts a new tool that is in
    // no library until it is applied; a tree row and a sort heading change what the list
    // shows; a preset's material button shows its fields.
    crate::tool_library::edit::NEW_KIND,
    crate::tool_library::edit::SHOW_NODE,
    crate::tool_library::edit::SORT_BY,
    crate::editors::MATERIAL_OF_PRESET,
    // The Preferences in groups (M2i.9): a group's entry shows its rows; a library's *move
    // up*, *move down* and *remove…* change the dialog's order or ask for the confirmation.
    crate::prefs::groups::GROUP_ENTRY,
    crate::prefs::groups::LIBRARY_BUTTON,
];

/// What the shell reads back after an action changed what it shows: the job (`job.get`), the
/// 3D view (`view.scene`) and, for a setup whose program is no longer current, which of its
/// operations the next calculation plans again ([`PLANS`], M2g.3). They change nothing.
pub const READS: [&str; 3] = ["job.get", "view.scene", PLANS];

/// What follows an action that opens a job or changes a tool library while a job with tools
/// from a library is open (M2i.7, `library_link.rs`): the job's linked tools are refreshed
/// from their libraries, as one undo step that the Messages tab spells out.
pub const REFRESH: &str = "tools.sync";

/// Which operations of a setup the next calculation plans again (M2g.3): what marks them out
/// of date ([`crate::Shell::ask_plans`]).
pub const PLANS: &str = "toolpath.plans";

/// What the geometry selection mode reads while an operation's contours are chosen (M2d.2,
/// `crate::geometry_mode`): the area the operation would cut, when the mode starts and once
/// after each change of the choice, the editor's form or the job. It changes nothing, and may
/// follow any step that changes what is chosen.
pub const CUT_REGION: &str = "op.region";

/// What an editor runs when the user leaves one of its fields (M2b.20): the job validator on
/// the job as the edit would leave it, at most once per change, sending no edit. It changes
/// nothing, and may follow any step, since leaving a field is a part of the next one.
pub const ON_LEAVE: &str = "job.validate";

/// What an editor reads besides its commands when its Name field (the item's id) changed
/// (M2c.1): the fields naming the item, which its check and its apply rename too, in the same
/// `job.edit`. It changes nothing, and runs with the check on leaving a field or the apply.
pub const REFERENCES: &str = "job.references";

/// What the shell runs on its first frame: the commands on offer, the machine library and
/// the user's tool library (M2b.25; the demo tools when none is stored; not run for a stored
/// library refused unread, too large or not text).
pub const START: [&str; 3] = ["command.list", "machine.list", "tools.load"];

/// A keyboard shortcut (M2b.14): its key and the actions it runs, each exactly as clicking
/// its button does (the same code, so the same commands). Which of them runs depends on what
/// is open or selected.
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub key: egui::KeyboardShortcut,
    /// The actions it runs (labels of [`ACTIONS`], [`LOCAL`] or [`PLAYBACK`]); their buttons
    /// name the key in their tooltips.
    pub actions: &'static [&'static str],
    /// What it runs instead when none of `actions` can (*Ctrl+S* on a job without a file:
    /// *Save as…*); their tooltips do not name it.
    pub otherwise: &'static [&'static str],
    pub when: When,
}

/// When a [`Shortcut`] fires. None fires while the unsaved edits prompt is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Also while a text field has focus: no text field uses the key (*Ctrl+N*, *Ctrl+O*,
    /// *Ctrl+W*, *Ctrl+S*, *Ctrl+Shift+S*).
    Always,
    /// While no text field has focus: a text field undoes and redoes its own typing with
    /// *Ctrl+Z* and *Ctrl+Y*; *Ctrl+,* (the Preferences) waits until the typing is done.
    NotTyping,
    /// While no widget has keyboard focus: a focused field or button takes the key itself
    /// (*Space*, *F*, the digits, the left and right arrows). The job tree's arrow keys, Home,
    /// End and Enter are no shortcuts: they are the tree's while one of its rows has the focus
    /// (M2b.24).
    Unfocused,
    /// While no widget has keyboard focus, or a row of the job tree has it (*Delete*: it
    /// removes the selected node, which is the focused row, M2b.24; *H* hides or shows the
    /// selected operation or part, *P* switches the selected operation off or on, M2g.2).
    UnfocusedOrTree,
    /// While no widget has keyboard focus and the pointer is over the 3D view's canvas, or the
    /// canvas has the focus (M2m.15): the view's camera keys (*F*, *1*–*4*). A key typed with
    /// the pointer elsewhere, after a field lost the focus, leaves the view as it was.
    InView,
    /// Only in a text field of an editor: *Enter* applies that editor.
    InEditorField,
}

const fn key(
    modifiers: egui::Modifiers,
    key: egui::Key,
    actions: &'static [&'static str],
    when: When,
) -> Shortcut {
    Shortcut {
        key: egui::KeyboardShortcut::new(modifiers, key),
        actions,
        otherwise: &[],
        when,
    }
}

const CTRL: egui::Modifiers = egui::Modifiers::COMMAND;
const CTRL_SHIFT: egui::Modifiers = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);
const PLAIN: egui::Modifiers = egui::Modifiers::NONE;
const ALT: egui::Modifiers = egui::Modifiers::ALT;

/// Every keyboard shortcut, in the order they are looked for. A shortcut matches with Shift
/// held too, so those with Shift come first (*Ctrl+Shift+S* before *Ctrl+S*).
pub const SHORTCUTS: &[Shortcut] = &[
    key(CTRL, egui::Key::N, &["New job"], When::Always),
    key(CTRL, egui::Key::O, &["Open…"], When::Always),
    key(
        CTRL,
        egui::Key::W,
        &[crate::ribbon::CLOSE_JOB],
        When::Always,
    ),
    key(CTRL_SHIFT, egui::Key::S, &["Save as…"], When::Always),
    Shortcut {
        otherwise: &["Save as…"],
        ..key(CTRL, egui::Key::S, &["Save"], When::Always)
    },
    key(CTRL_SHIFT, egui::Key::Z, &["Redo"], When::NotTyping),
    key(CTRL, egui::Key::Z, &["Undo"], When::NotTyping),
    key(CTRL, egui::Key::Y, &["Redo"], When::NotTyping),
    // The selected operation one place earlier or later in its setup's run order (M2c.7): a
    // text field moves its cursor with them.
    key(
        ALT,
        egui::Key::ArrowUp,
        &[crate::job_tree::MOVE_UP],
        When::NotTyping,
    ),
    key(
        ALT,
        egui::Key::ArrowDown,
        &[crate::job_tree::MOVE_DOWN],
        When::NotTyping,
    ),
    // The node selected in the job tree (M2b.17): an operation, a part, a tool, a setup, as
    // the bin on its row does (M2f.2).
    key(
        PLAIN,
        egui::Key::Delete,
        &[
            crate::job_tree::REMOVE_OP,
            crate::job_tree::REMOVE_TOOL,
            crate::job_tree::REMOVE_LASER,
            crate::job_tree::REMOVE_PART,
            crate::job_tree::REMOVE_SETUP,
        ],
        When::UnfocusedOrTree,
    ),
    // The selected node hidden or shown in the 3D view (M2g.2), as its eye does.
    key(
        PLAIN,
        egui::Key::H,
        &[
            crate::job_tree::HIDE_OP,
            crate::job_tree::SHOW_OP,
            crate::job_tree::HIDE_PART,
            crate::job_tree::SHOW_PART,
            crate::job_tree::HIDE_STOCK,
            crate::job_tree::SHOW_STOCK,
            crate::job_tree::HIDE_PARTS,
            crate::job_tree::SHOW_PARTS,
            crate::job_tree::HIDE_OPERATIONS,
            crate::job_tree::SHOW_OPERATIONS,
            crate::job_tree::HIDE_PROPERTIES,
            crate::job_tree::SHOW_PROPERTIES,
            crate::job_tree::HIDE_SETUP,
            crate::job_tree::SHOW_SETUP,
        ],
        When::UnfocusedOrTree,
    ),
    // The selected operation put in the program or left out (M2d.4, M2g.2), as its *In
    // program* switch does.
    key(
        PLAIN,
        egui::Key::P,
        &[
            crate::job_tree::SWITCH_OFF_OP,
            crate::job_tree::SWITCH_ON_OP,
        ],
        When::UnfocusedOrTree,
    ),
    key(
        PLAIN,
        egui::Key::Enter,
        &[
            "Apply operation",
            "Add the operation",
            "Apply part",
            "Apply setup",
            "Add the setup",
            crate::editors::APPLY_PROPERTIES,
            crate::editors::ADD_PROPERTIES,
            "Apply tool",
            "Add the tool",
        ],
        When::InEditorField,
    ),
    key(PLAIN, egui::Key::F, &[crate::view3d::FIT_ALL], When::InView),
    key(PLAIN, egui::Key::Num1, &["Top"], When::InView),
    key(PLAIN, egui::Key::Num2, &["Front"], When::InView),
    key(PLAIN, egui::Key::Num3, &["Right"], When::InView),
    key(PLAIN, egui::Key::Num4, &["Iso"], When::InView),
    // Plays and pauses an open playback; without one, opens it as Simulate does.
    key(
        PLAIN,
        egui::Key::Space,
        &["Play", "Pause", crate::view3d::SIMULATE],
        When::Unfocused,
    ),
    // One step back or on in an open playback (M2b.22).
    key(PLAIN, egui::Key::ArrowLeft, &["Back"], When::Unfocused),
    key(
        PLAIN,
        egui::Key::ArrowRight,
        &[crate::view3d::playback::FORWARD],
        When::Unfocused,
    ),
    // Collapse or expand a panel (M2b.9); no text field uses these keys.
    key(
        CTRL,
        egui::Key::B,
        &[crate::panels::COLLAPSE_TREE, crate::panels::EXPAND_TREE],
        When::Always,
    ),
    key(
        CTRL,
        egui::Key::I,
        &[
            crate::panels::COLLAPSE_INSPECTOR,
            crate::panels::EXPAND_INSPECTOR,
        ],
        When::Always,
    ),
    key(
        CTRL,
        egui::Key::J,
        &[crate::panels::COLLAPSE_BOTTOM, crate::panels::EXPAND_BOTTOM],
        When::Always,
    ),
    // The Preferences dialog (M2c.4); not while typing, where the key is the field's.
    key(
        CTRL,
        egui::Key::Comma,
        &[crate::prefs::PREFERENCES],
        When::NotTyping,
    ),
];

/// The keys that run the action labelled `label`, as its tooltip names them (`Ctrl+Shift+Z or
/// Ctrl+Y`; `⌘` for Ctrl on a Mac); `None` when no key does.
pub fn shortcut_text(ctx: &egui::Context, label: &str) -> Option<String> {
    let keys: Vec<String> = SHORTCUTS
        .iter()
        .filter(|s| s.actions.contains(&label))
        .map(|s| match s.when {
            When::InEditorField => "Enter in one of its fields".to_owned(),
            _ => ctx.format_shortcut(&s.key),
        })
        .collect();
    (!keys.is_empty()).then(|| keys.join(" or "))
}

/// `text` and a line naming the keys of the action labelled `label` ([`shortcut_text`]), for
/// a tooltip.
pub fn with_shortcut(ctx: &egui::Context, text: &str, label: &str) -> String {
    match shortcut_text(ctx, label) {
        Some(k) => format!("{text}\nShortcut: {k}"),
        None => text.to_owned(),
    }
}

/// The action labelled `label`: a button, a row by its prefix ([`ROWS`]), a drop or a gesture.
pub fn action(label: &str) -> Option<&'static Action> {
    ACTIONS
        .iter()
        .chain(DROPS)
        .chain(GESTURES)
        .find(|a| a.label == label)
        .or_else(|| ROWS.iter().find(|a| label.starts_with(a.label)))
}

/// The areas of the window an action's button may have as its home (D62, architecture §9.1,
/// "One role per area"): the ribbon holds the tools, the job tree the structure edits, the
/// program bar the selected setup's program's calculation, playback and export (M2g.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Ribbon,
    Tree,
    ProgramBar,
    /// The 3D view's panel: its colour key's entries and fold (M2i.2).
    View,
}

/// The home of the action labelled `label`, for the actions D62 places (M2f.6, M2g.10): the
/// job tree's structure edits (a row's bin, eye and switch, the run order), the program bar's
/// *Calculate setup*, *Calculate all*, *Simulate* and *Export G-code…*, the ribbon's tools, and
/// the 3D view's colour key (M2i.2). `None` for the rest: an editor's own buttons, the 3D view's
/// other controls and the bottom panel's,
/// windows and prompts. A button of a placed action stands in its home only; its secondary
/// routes (keys, context menus) are no buttons of an area.
pub fn home(label: &str) -> Option<Area> {
    if crate::program_bar::ACTIONS.contains(&label) {
        return Some(Area::ProgramBar);
    }
    // The colour key is the switch of the move classes drawn (M2i.2): it stands in the 3D
    // view, not in the job tree.
    if [crate::view3d::KEY_HIDE, crate::view3d::KEY_SHOW]
        .iter()
        .any(|p| label.starts_with(p))
        || [crate::view3d::KEY_FOLD, crate::view3d::KEY_UNFOLD].contains(&label)
    {
        return Some(Area::View);
    }
    let tree = [
        crate::job_tree::REMOVE_OP,
        crate::job_tree::REMOVE_TOOL,
        crate::job_tree::REMOVE_LASER,
        crate::job_tree::REMOVE_PART,
        crate::job_tree::REMOVE_SETUP,
        crate::job_tree::SWITCH_OFF_OP,
        crate::job_tree::SWITCH_ON_OP,
        crate::job_tree::HIDE_OP,
        crate::job_tree::SHOW_OP,
        crate::job_tree::HIDE_PART,
        crate::job_tree::SHOW_PART,
        crate::job_tree::HIDE_STOCK,
        crate::job_tree::SHOW_STOCK,
        crate::job_tree::HIDE_PARTS,
        crate::job_tree::SHOW_PARTS,
        crate::job_tree::HIDE_OPERATIONS,
        crate::job_tree::SHOW_OPERATIONS,
        crate::job_tree::HIDE_PROPERTIES,
        crate::job_tree::SHOW_PROPERTIES,
        crate::job_tree::HIDE_SETUP,
        crate::job_tree::SHOW_SETUP,
    ];
    if tree.iter().any(|p| label.starts_with(p))
        || [crate::job_tree::MOVE_UP, crate::job_tree::MOVE_DOWN].contains(&label)
    {
        return Some(Area::Tree);
    }
    if crate::ribbon::action_icon(label).is_some() || label == "Open recent" {
        return Some(Area::Ribbon);
    }
    None
}

/// The view cube's faces, edges and corners beyond *Top*, *Front*, *Right* and *Iso* (M2g.11,
/// [`LOCAL`]): each turns the camera and fits, and runs no command.
pub const VIEW_CUBE: &[&str] = &crate::view3d::view_cube::NEW_NAMES;

/// Whether the button labelled `label` is an action of the table: one that runs commands (a
/// button, a row, a drop, a gesture), plays back, opens an editor, or is host-local. Every
/// button the UI shows is one, and a context menu's entries (M2f.5) are such buttons' names.
pub fn classified(label: &str) -> bool {
    action(label).is_some()
        || PLAYBACK.contains(&label)
        || OPENERS.iter().any(|(l, _)| *l == label)
        || LOCAL.contains(&label)
        || VIEW_CUBE.contains(&label)
        || LOCAL_PREFIXES.iter().any(|p| label.starts_with(p))
}

/// The tooltip of a button: the commands it runs, or those of the editor it opens.
pub fn tooltip(label: &str) -> Option<String> {
    let a = action(label).or_else(|| {
        OPENERS
            .iter()
            .find(|(opener, _)| *opener == label)
            .and_then(|(_, apply)| action(apply))
    })?;
    let mut s = format!("Runs {}", a.commands.join(", then "));
    if !a.on_failure.is_empty() {
        s.push_str(&format!(
            " ({} when verification fails, for the findings' points and the failing program's path)",
            a.on_failure.join(", then ")
        ));
    }
    if !a.with_library_tool.is_empty() {
        s.push_str(&format!(
            " ({} in place of the last with a tool from your tool library)",
            a.with_library_tool.join(", then ")
        ));
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_unique_and_openers_open_actions() {
        let mut labels: Vec<&str> = ACTIONS.iter().map(|a| a.label).collect();
        labels.extend(OPENERS.iter().map(|(o, _)| *o));
        labels.extend(LOCAL);
        labels.extend(VIEW_CUBE);
        labels.extend(PLAYBACK);
        labels.extend(ROWS.iter().chain(DROPS).chain(GESTURES).map(|a| a.label));
        let n = labels.len();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), n, "a label is listed twice");
        for (opener, apply) in OPENERS {
            assert!(action(apply).is_some(), "{opener} opens {apply}");
        }
        assert_eq!(
            tooltip("Add pocket").as_deref(),
            Some(
                "Runs job.validate, then op.add (job.edit in place of the last with a tool \
                 from your tool library)"
            )
        );
        assert_eq!(
            tooltip("Import part…").as_deref(),
            Some("Runs part.import, then job.edit")
        );
        assert_eq!(
            action("Recent part: plate.dxf in /w").map(|a| a.label),
            Some(crate::files::RECENT_PART)
        );
        assert_eq!(tooltip("Open…").as_deref(), Some("Runs job.open"));
        assert_eq!(tooltip("Clear messages"), None);
    }

    /// Every shortcut runs actions of the tables; no key is listed twice; the tooltips name
    /// the keys.
    #[test]
    fn shortcuts_run_listed_actions() {
        let mut keys = Vec::new();
        for s in SHORTCUTS {
            for a in s.actions.iter().chain(s.otherwise) {
                assert!(
                    action(a).is_some()
                        || LOCAL.contains(a)
                        || LOCAL_PREFIXES.contains(a)
                        || PLAYBACK.contains(a),
                    "{a}"
                );
            }
            assert!(!keys.contains(&s.key), "{:?}", s.key);
            keys.push(s.key);
        }
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Nix);
        let text = |label| shortcut_text(&ctx, label);
        assert_eq!(text("Redo").as_deref(), Some("Ctrl+Shift+Z or Ctrl+Y"));
        assert_eq!(text("Save").as_deref(), Some("Ctrl+S"));
        assert_eq!(text("Save as…").as_deref(), Some("Ctrl+Shift+S"));
        assert_eq!(text("Top").as_deref(), Some("1"));
        assert_eq!(
            text(crate::job_tree::REMOVE_PART).as_deref(),
            Some("Delete")
        );
        // The run order's keys (M2c.7); the bin names Delete.
        assert_eq!(text(crate::job_tree::MOVE_UP).as_deref(), Some("Alt+Up"));
        assert_eq!(
            text(crate::job_tree::MOVE_DOWN).as_deref(),
            Some("Alt+Down")
        );
        assert_eq!(text(crate::job_tree::REMOVE_OP).as_deref(), Some("Delete"));
        // The eye's key (M2g.2), for each of its labels, and the In program switch's.
        for &eye in crate::job_tree::EYES {
            assert_eq!(text(eye).as_deref(), Some("H"));
            assert_eq!(tooltip(&format!("{eye}pocket")), None);
        }
        assert_eq!(text(crate::job_tree::SWITCH_OFF_OP).as_deref(), Some("P"));
        assert_eq!(text(crate::job_tree::SWITCH_ON_OP).as_deref(), Some("P"));
        assert_eq!(
            tooltip("Switch off operation pocket").as_deref(),
            Some("Runs op.update")
        );
        assert_eq!(
            tooltip("Remove operation pocket").as_deref(),
            Some("Runs op.remove")
        );
        assert_eq!(text("Pause").as_deref(), Some("Space"));
        assert_eq!(text("Back").as_deref(), Some("Left"));
        assert_eq!(text("Forward").as_deref(), Some("Right"));
        assert_eq!(
            text("Apply part").as_deref(),
            Some("Enter in one of its fields")
        );
        assert_eq!(text("Open"), None);
        assert_eq!(
            with_shortcut(&ctx, "Fit the view", crate::view3d::FIT_ALL),
            "Fit the view\nShortcut: F"
        );
        // The panels' keys (M2b.9) name both of their buttons.
        for (label, key) in [
            (crate::panels::COLLAPSE_TREE, "Ctrl+B"),
            (crate::panels::EXPAND_TREE, "Ctrl+B"),
            (crate::panels::COLLAPSE_INSPECTOR, "Ctrl+I"),
            (crate::panels::EXPAND_INSPECTOR, "Ctrl+I"),
            (crate::panels::COLLAPSE_BOTTOM, "Ctrl+J"),
            (crate::panels::EXPAND_BOTTOM, "Ctrl+J"),
        ] {
            assert_eq!(text(label).as_deref(), Some(key), "{label}");
        }
        assert_eq!(
            text(crate::prefs::PREFERENCES).as_deref(),
            Some("Ctrl+Comma")
        );
    }
}
