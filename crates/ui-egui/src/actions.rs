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
    /// no report of a failing program, `sim.render_png` reports on it (§9.1, M2.5).
    pub on_failure: Option<&'static str>,
}

const fn act(label: &'static str, commands: &'static [&'static str]) -> Action {
    Action {
        label,
        commands,
        on_failure: None,
    }
}

const fn calculate(label: &'static str) -> Action {
    Action {
        label,
        commands: &["job.run"],
        on_failure: Some("sim.render_png"),
    }
}

/// Every action that runs a command.
pub const ACTIONS: &[Action] = &[
    // Ribbon, Job tab.
    act("New job", &["job.new"]),
    act("Open", &["job.open"]),
    act("Save", &["job.save"]),
    act("Save as", &["job.save"]),
    // The same with the native dialogs (M2b.5): the dialog picks the path, nothing else.
    act("Open…", &["job.open"]),
    act("Save as…", &["job.save"]),
    act("Undo", &["job.undo"]),
    act("Redo", &["job.redo"]),
    act("Remove setup", &["job.edit"]),
    // Ribbon, Geometry tab: the file is read and hashed, then added to the job.
    act("Import part", &["part.import", "job.edit"]),
    act("Import part…", &["part.import", "job.edit"]),
    // Ribbon, Toolpaths tab.
    act("Move up", &["op.move"]),
    act("Move down", &["op.move"]),
    act("Remove operation", &["op.remove"]),
    calculate("Calculate setup"),
    // The strip beside the ribbon tabs.
    calculate("Calculate all"),
    // Ribbon, Export tab.
    act("Export G-code", &["job.run"]),
    act("Export G-code…", &["job.run"]),
    // Ribbon, Simulation tab: the same as the 3D view's Simulate.
    act("Play back", &["sim.stock"]),
    // The start screen, while no job is open (M2b.5): an imported part starts a new job.
    act("Start a new job", &["job.new"]),
    act("Open a job…", &["job.open"]),
    act("Import a part…", &["part.import", "job.new", "job.edit"]),
    // Left panel, Setup tab. An editor checks the job its edit would leave with the job
    // validator before it sends the edit (M2b.4); a problem stops it there.
    act("Machine", &["job.edit"]),
    act("Add the setup", &["job.validate", "job.edit"]),
    act("Apply setup", &["job.validate", "job.edit"]),
    // Inspector.
    act("Add the operation", &["job.validate", "op.add"]),
    act("Apply operation", &["job.validate", "op.update"]),
    act("Apply part", &["job.validate", "job.edit"]),
    act("Remove part", &["job.edit"]),
    // The part's placement presets (M2b.16): each one `job.edit` of its transform.
    act(crate::placement::CENTRE_ON_TOP, &["job.edit"]),
    act(crate::placement::CENTRE, &["job.edit"]),
    act(crate::placement::TOP, &["job.edit"]),
    act(crate::placement::BOTTOM, &["job.edit"]),
    act(crate::placement::BACK_LEFT, &["job.edit"]),
    act(crate::placement::BACK_RIGHT, &["job.edit"]),
    act(crate::placement::FRONT_LEFT, &["job.edit"]),
    act(crate::placement::FRONT_RIGHT, &["job.edit"]),
    act(crate::placement::ORIGIN, &["job.edit"]),
    // The 3D view's picked contours as the operation's geometry selection (M2b.6).
    act(crate::selection::USE_PICKED_CONTOURS, &["op.update"]),
    // Tool library window.
    act("Add the tool", &["job.validate", "job.edit"]),
    act("Apply tool", &["job.validate", "job.edit"]),
    act("Remove tool", &["job.edit"]),
    // The user's tool library (M2b.25): a library tool copied into the job; a job tool saved
    // to the library, which the engine checks before the shell stores it in its settings.
    act("Add to job", &["job.edit"]),
    act("Save to library", &["tools.check"]),
    act("Remove from library", &["tools.check"]),
    // 3D view, and its playback bar (M2.6).
    act("Reload view", &["view.scene"]),
    act("Simulate", &["sim.stock"]),
    act("Update stock", &["sim.stock"]),
    // The 3D view's empty states (M2b.10): the same as the ribbon's Import part… and
    // Calculate setup.
    act(crate::empty_state::IMPORT, &["part.import", "job.edit"]),
    calculate(crate::empty_state::CALCULATE),
];

/// Buttons whose label ends in data, by the prefix of their label: the rows of the start
/// screen and the *Open recent* menu (M2b.5; the rest is the file,
/// [`crate::files::recent_label`]): a recent job opens, a recent part is imported into the
/// open job or a new one, an example job opens; and the tool library window's *Save as preset
/// for <material>* (M2b.25), the selected setup's stock material.
pub const ROWS: &[Action] = &[
    act(crate::files::RECENT_JOB, &["job.open"]),
    act(
        crate::files::RECENT_PART,
        &["part.import", "job.new", "job.edit"],
    ),
    act(crate::files::EXAMPLE, &["job.open"]),
    act(SAVE_PRESET, &["tools.check"]),
];

/// The start of the label of *Save as preset for <material>* ([`ROWS`]).
pub const SAVE_PRESET: &str = "Save as preset for ";

/// Files dropped onto the window (M2b.5), no button: a job file opens; a part is imported into
/// the open job, or into a new one. The UI tests drop them by these names.
pub const DROPS: &[Action] = &[
    act("Drop a job file", &["job.open"]),
    act("Drop a part file", &["part.import", "job.new", "job.edit"]),
];

/// The playback bar's controls (M2.6) other than *Update stock*: they move the step shown or
/// change what is drawn, and run nothing themselves. While a playback is open the shell follows
/// the step shown with [`FOLLOW`] once the position rests, whichever control moved it.
pub const PLAYBACK: &[&str] = &[
    "Start",
    "Back",
    "Play",
    "Pause",
    "Step",
    "End",
    "Simulated stock",
    "Close playback",
];

/// The stocks for the step a playback shows and the steps around or ahead of it, in one pass:
/// `sim.stock` without the path (`include_path: false`, `at` and `at_many`), run by the
/// shell's stock policy while a playback is open and by *Update stock*. It changes nothing.
pub const FOLLOW: &str = "sim.stock";

/// Buttons that open an editor and run nothing themselves, with the action that applies it.
pub const OPENERS: &[(&str, &str)] = &[
    ("Add setup", "Add the setup"),
    // The 3D view's empty state for a job without a setup (M2b.10), as Add setup.
    (crate::empty_state::ADD_SETUP, "Add the setup"),
    ("Add facing", "Add the operation"),
    ("Add profile", "Add the operation"),
    ("Add pocket", "Add the operation"),
    ("Add drill", "Add the operation"),
    ("Add Z-level roughing", "Add the operation"),
    ("Add raster finishing", "Add the operation"),
    ("Add waterline", "Add the operation"),
    ("Edit tools", "Add the tool"),
    ("New tool", "Add the tool"),
];

/// Buttons that run no command: they cancel an editor, move the 3D view, locate or acknowledge
/// a finding or a message, clear the messages or show them from the toast, copy text, or are
/// egui's window controls. Tabs ([`crate::RibbonTab`],
/// [`crate::LeftTab`], [`crate::BottomTab`]) and the rows of lists (tools, parts, operations,
/// G-code lines and files, which select) run none either.
pub const LOCAL: &[&str] = &[
    "Cancel new operation",
    "Cancel new setup",
    "Fit",
    "Top",
    "Front",
    "Right",
    "Iso",
    "Locate",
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
    crate::messages::SHOW_PLACE,
    crate::messages::SHOW_FINDINGS,
    crate::messages::COPY_DETAILS,
    crate::messages::DETAILS,
    // The ribbon's buttons that show a panel's tab (M2b.2).
    "Show parts",
    "Show verify report",
    // An editor's collapsed section of the fields most jobs leave at their defaults (M2b.1),
    // one per editor (M2b.4).
    "Advanced operation fields",
    "Advanced setup fields",
    "Advanced part fields",
    "Advanced tool fields",
    // A tool's list of feed presets (M2b.4): an item added to the form; *Apply tool* sends it.
    "Add preset",
    "Close window",
    "Hide",
    "Show",
    // Empties the 3D view's selection (M2b.6); picking itself is a click on the canvas, no
    // button, and runs nothing.
    crate::selection::CLEAR_PICKS,
    // The 3D view's empty states (M2b.10): they show the Toolpaths tab, the Verify tab or the
    // Messages tab.
    crate::empty_state::CHOOSE_OPERATION,
    crate::empty_state::FINDINGS,
    crate::empty_state::ERROR,
];

/// Buttons that run no command, by the start of their label: a list item's removal in a form
/// (`Remove preset 2`), which *Apply tool* sends.
pub const LOCAL_PREFIXES: &[&str] = &["Remove preset "];

/// What the shell reads back after an action changed what it shows: the job (`job.get`) and
/// the 3D view (`view.scene`). They change nothing.
pub const READS: [&str; 2] = ["job.get", "view.scene"];

/// What the shell runs on its first frame: the commands on offer, the machine library and
/// the user's tool library (M2b.25; the demo tools when none is stored; not run for a stored
/// library refused unread, too large or not text).
pub const START: [&str; 3] = ["command.list", "machine.list", "tools.load"];

/// The action labelled `label`: a button, a row by its prefix ([`ROWS`]) or a drop.
pub fn action(label: &str) -> Option<&'static Action> {
    ACTIONS
        .iter()
        .chain(DROPS)
        .find(|a| a.label == label)
        .or_else(|| ROWS.iter().find(|a| label.starts_with(a.label)))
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
    if let Some(f) = a.on_failure {
        s.push_str(&format!(
            " ({f} when verification fails, for the findings' points)"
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
        labels.extend(PLAYBACK);
        labels.extend(ROWS.iter().chain(DROPS).map(|a| a.label));
        let n = labels.len();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), n, "a label is listed twice");
        for (opener, apply) in OPENERS {
            assert!(action(apply).is_some(), "{opener} opens {apply}");
        }
        assert_eq!(
            tooltip("Add pocket").as_deref(),
            Some("Runs job.validate, then op.add")
        );
        assert_eq!(
            tooltip("Import part").as_deref(),
            Some("Runs part.import, then job.edit")
        );
        assert_eq!(
            action("Recent part: plate.dxf in /w").map(|a| a.label),
            Some(crate::files::RECENT_PART)
        );
        assert_eq!(tooltip("Open…").as_deref(), Some("Runs job.open"));
        assert_eq!(tooltip("Clear messages"), None);
    }
}
