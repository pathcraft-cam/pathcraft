//! Plain-language explanations of every error and diagnostic code the engine reports
//! (architecture §9, "Explanations"; the desktop UI's Messages tab, §9.1, M2b.3).
//!
//! One table, [`EXPLANATIONS`], for the codes of every layer whose problems reach a command's
//! result: the engine's own, the job model's, the strategies', the post-processor's and the
//! IR's, the oracle's findings, the G-code reader's codes (which the oracle's findings carry in
//! `detail`) and the front ends' last-resort guard (`internal_panic`, `session_reset`). It lives
//! in the engine, the lowest crate every front end uses, so the CLI and MCP can show the same
//! text as the UI. The test `every_code_has_an_explanation` reads the codes from where they are
//! defined (the `code` modules and the literal codes of `CommandError::new`, `Diagnostic::new`
//! and the like) and fails for any code without an entry here, and for an entry whose code no
//! longer exists.
//!
//! A code keeps one meaning wherever it is raised (`envelope` from the post or the oracle,
//! `unsupported` from the job model, a strategy or the oracle), so one explanation fits each,
//! with one exception that depends on where it points: `parse` in a command's params is a
//! malformed request, not a file to correct ([`explain_at`]).
//! The message that comes with a code says the particulars; the explanation says what the code
//! means and what to do about it.

use crate::Location;
use serde::Serialize;

/// What a code means, for people who run CNC machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Explanation {
    pub code: &'static str,
    /// A few words, as a heading.
    pub title: &'static str,
    /// What happened, in one or two sentences.
    pub meaning: &'static str,
    /// What to do about it.
    pub action: &'static str,
}

const fn e(
    code: &'static str,
    title: &'static str,
    meaning: &'static str,
    action: &'static str,
) -> Explanation {
    Explanation {
        code,
        title,
        meaning,
        action,
    }
}

/// The explanation of `code`, if it has one.
pub fn explain(code: &str) -> Option<&'static Explanation> {
    EXPLANATIONS.iter().find(|x| x.code == code)
}

/// The explanation of `code` as reported at `location`. The same as [`explain`] but for `parse`
/// in a command's params ([`Location::Param`]): a value the caller sent (a `job.edit` patch, an
/// inline `job`) that the job format cannot read, which is not a file to correct.
pub fn explain_at(code: &str, location: Option<&Location>) -> Option<&'static Explanation> {
    match location {
        Some(Location::Param { .. }) if code == PARSE_IN_PARAMS.code => Some(&PARSE_IN_PARAMS),
        _ => explain(code),
    }
}

/// `parse` in a command's params, for [`explain_at`].
pub const PARSE_IN_PARAMS: Explanation = e(
    "parse",
    "Request not readable",
    "A value the command was given (an edit to the job, or a job passed inline) is not valid \
     for the job format: an unknown field, a value not in its list or of the wrong type, at the \
     parameter named. The request was refused and nothing was changed.",
    "From the desktop app this is a PathCraft bug: report it with the command (Copy in the \
     Commands tab). From an agent or a script, correct the parameter at the location.",
);

/// Every code with its explanation, grouped by where it is raised.
pub const EXPLANATIONS: &[Explanation] = &[
    // --- Commands and the session (`engine::code`) -------------------------------------------
    e(
        "unknown_command",
        "Unknown command",
        "The command id is not in the registry: the caller and this build of PathCraft disagree \
         about which commands exist.",
        "Check the id against `command.list`. From the desktop app this is a PathCraft bug; \
         report it with the command from the Commands tab.",
    ),
    e(
        "invalid_params",
        "Invalid command parameters",
        "A parameter of the command is missing, has the wrong type or is out of range; the \
         location names the parameter.",
        "Correct the parameter named at the location. From the desktop app this is a PathCraft \
         bug; report it with the command from the Commands tab.",
    ),
    e(
        "invalid_job",
        "The job is not valid",
        "The job, or the edit to it, breaks a rule of the job format. Every problem is listed \
         with the field it points to, and nothing was changed.",
        "Locate each problem listed with it, correct the field, and apply again.",
    ),
    e(
        "invalid_tool_library",
        "The tool library is not valid",
        "The tool library file, or the library as an edit would leave it, is not a \
         pathcraft.tools/1 library: not JSON, another format, larger than 1 MiB, or a tool or \
         preset that breaks a rule of the format. Every problem is listed with its place; \
         nothing was stored.",
        "In the desktop app the library starts empty and the file is kept beside it as \
         tools-unreadable.json when a tool is next saved; correct or remove the file in the \
         configuration directory to use it again. Otherwise correct the place named.",
    ),
    e(
        "demo_tools",
        "Demo tools",
        "There is no tool library yet, so PathCraft offers the demo tools of a fresh \
         installation. Their presets are worked out from public-domain machining handbooks \
         and marked as demo values.",
        "Check every demo value against your tool maker's figures before cutting; save your \
         own tools to the library from a job.",
    ),
    e(
        "import_failed",
        "The part file could not be read",
        "The file is not a valid STL, STEP, 3MF, DXF or SVG file, or uses something the \
         importer does not support; the message says what and where.",
        "Check the file in the program that made it and export it again (a DXF as lines, arcs \
         and polylines), then import it again.",
    ),
    e(
        "io",
        "File not readable or writable",
        "A file could not be read or written: it does not exist, the path is relative where an \
         absolute one is needed, or the permissions forbid it.",
        "Check the path (the desktop app takes absolute paths) and the permissions of the file \
         and its folder.",
    ),
    e(
        "part_changed",
        "The part file has changed",
        "The part file's content (its SHA-256) is not what the job recorded when the part was \
         imported, so the job may now describe another shape.",
        "If the new file is the one you want, remove the part and import it again so the job \
         records it; otherwise restore the original file.",
    ),
    e(
        "bounding_box",
        "Part size",
        "What the import read: the number of triangles or curves and the part's bounding box \
         in mm.",
        "Check that the size is what you expect. A part 25.4 times too small or too large was \
         read in the wrong units: import it again with or without 'File in inches'.",
    ),
    e(
        "import_warning",
        "Something in the file was skipped or repaired",
        "The importer read the file but left out or repaired something (an entity it does not \
         support, a gap, a degenerate triangle); the message says what.",
        "Check that what was left out does not matter for machining; otherwise fix the file and \
         import it again.",
    ),
    e(
        "import_info",
        "File content ignored",
        "The file holds content that does not change the shape, such as 3MF colours or \
         materials; it was ignored.",
        "Nothing to do.",
    ),
    e(
        "invalid_toolpath",
        "Internal toolpath error",
        "The generated toolpath, or the oracle's tolerance settings, break a rule they must \
         always meet. This is a PathCraft bug, not a problem of your job; nothing was written.",
        "Report it with the job file. Until it is fixed, another setting of the operation may \
         avoid it.",
    ),
    e(
        "verify_part",
        "Shape the program is checked against",
        "Which finished shape the oracle compares the cut stock with for this setup: the \
         setup's verify part, or the part its operations machine.",
        "Check that it is the part you mean to make; otherwise choose it under 'Verify against \
         part' in the Setup tab.",
    ),
    e(
        "feed_limited",
        "Feed lowered to the machine's limits",
        "Some moves of the operation run slower than its programmed feed, because at that feed \
         an axis would exceed the machine's axis feed limit, or a move down the tool axis would \
         exceed the machine's plunge limit. Steep moves of 3D operations are the usual \
         case. The program is still verified; it only takes longer.",
        "Nothing is required. For a program that runs as written, program feeds within the \
         limits, or raise the machine's axis or plunge limits if the machine allows it.",
    ),
    e(
        "no_open_job",
        "No job is open",
        "The command works on the open job, and no job is open.",
        "Create a job (New job) or open one (Open) in the Job tab.",
    ),
    e(
        "unsaved_changes",
        "Unsaved changes",
        "Opening or creating a job would throw away edits of the open job that are not saved.",
        "Save the job first, or tick 'Discard unsaved edits' and try again.",
    ),
    e(
        "nothing_to_undo",
        "Nothing to undo",
        "The open job has no edit left to take back.",
        "Nothing to do.",
    ),
    e(
        "nothing_to_redo",
        "Nothing to redo",
        "No edit was taken back since the last change, so there is nothing to make again.",
        "Nothing to do.",
    ),
    e(
        "no_change",
        "Nothing changed",
        "The edit left the job exactly as it was, so no undo step was recorded.",
        "Change a value before applying.",
    ),
    e(
        "undo_trimmed",
        "Oldest undo step dropped",
        "The undo history keeps the last 1000 steps; the oldest one was removed to make room.",
        "Nothing to do. Save the job to keep a state you may want to return to.",
    ),
    e(
        "part_paths_relative",
        "Part paths follow the saved file",
        "The job was saved to another folder and keeps its part paths relative, so the parts \
         are now looked for next to the new job file.",
        "Copy the part files next to the saved job, or give the parts absolute paths.",
    ),
    e(
        "undone",
        "Undone",
        "Which edit Undo took back.",
        "Nothing to do; Redo makes it again.",
    ),
    e(
        "redone",
        "Redone",
        "Which edit Redo made again.",
        "Nothing to do; Undo takes it back.",
    ),
    e(
        "verification_failed",
        "Verification failed: nothing was written",
        "The oracle found at least one blocking problem in the posted G-code (a gouge, a rapid \
         into material, a machine limit, …), so no file was written.",
        "Open the Verify tab: each blocking finding names its place. Fix the operation or setup \
         it points to and Calculate again.",
    ),
    e(
        "no_stock_model",
        "No stock to show",
        "The oracle could not build its model of the stock (for example a stock shape it cannot \
         model yet, or a grid too large), so there is nothing to draw or play back.",
        "Read the findings that come with it; a box stock, or a smaller one, can be modelled.",
    ),
    e(
        "disabled",
        "Operation switched off",
        "The operation is disabled, so it was not calculated and is not in the program.",
        "Tick 'Enabled' in the operation's editor to include it.",
    ),
    e(
        "job_frame",
        "Shown in the job's frame",
        "The setup has no operations yet, so its stock and workpiece frame are not worked out; \
         the parts are shown where the job places them.",
        "Add an operation to see the part in the setup's frame with its stock.",
    ),
    e(
        "no_toolpath",
        "No toolpath yet",
        "Nothing was calculated for this setup in this session, so there is no toolpath to show.",
        "Calculate the setup.",
    ),
    e(
        "simulated",
        "Calculated for the simulation",
        "No program of the setup was in the session, so it was generated, posted and verified \
         for the simulation; nothing was written.",
        "Nothing to do.",
    ),
    e(
        "session_reset",
        "Session cleared after an internal error",
        "After an internal error PathCraft cleared the parts and programs it had loaded; the \
         open job and its undo history are kept.",
        "Calculate again; the parts are read again from their files.",
    ),
    e(
        "internal_panic",
        "Internal error",
        "PathCraft hit an internal error (a bug) while running the command. It was caught, \
         nothing was written, and the app keeps running.",
        "Report it with the job file and the command (Copy in the Commands tab), then try \
         again.",
    ),
    // --- Job, machine and tool files (`job::code`) ----------------------------------------------
    e(
        "parse",
        "File not readable",
        "The job, machine or tool text is not valid for its format: a JSON syntax error, an \
         unknown field or a value of the wrong type, at the line and column given.",
        "Correct the file at that line and column, or make it again in PathCraft.",
    ),
    e(
        "schema_version",
        "Unknown file format or version",
        "The file's `schema` names another format, or a version this build does not read.",
        "Check that it is a PathCraft file of the right kind (job, machine), or open it with \
         the PathCraft version that wrote it.",
    ),
    e(
        "invalid_value",
        "Value out of range",
        "A value breaks its rule: a negative or zero size, a bottom above the top, a feed of \
         0, an angle out of range, …; the message names the rule.",
        "Locate the field and enter a value within the range the message states.",
    ),
    e(
        "duplicate_id",
        "Id used twice",
        "Two items of one kind (parts, tools, setups, operations) have the same id; ids must \
         be unique.",
        "Give one of them another id.",
    ),
    e(
        "unknown_reference",
        "Reference to something that does not exist",
        "A field names an id that is not there: an operation's tool or part, a setup's verify \
         part or stock part, the job's machine.",
        "Choose an existing item, or add the missing tool, part or machine.",
    ),
    e(
        "unsupported_axis_mode",
        "Needs more than 3 axes",
        "The job, toolpath or G-code needs a tool axis other than straight down (+Z), a rotary \
         axis or rotary workholding, or an axis the machine does not have. The format allows \
         it, but this version machines on 3 axes only.",
        "Use table workholding and a vertical tool, or a machine with the axes the program \
         uses.",
    ),
    e(
        "unsupported",
        "Not supported yet",
        "The value or construct is valid, but this version does not handle it yet (for example \
         a cutter an operation cannot use yet, or a construct the oracle cannot judge). Nothing \
         was skipped silently.",
        "Choose a supported alternative (the message names what is supported, often a flat end \
         mill), or wait for a version that handles it.",
    ),
    e(
        "too_large",
        "Too large",
        "A count or size is above PathCraft's limit (triangles, curves, segments, cells, file \
         size), which keeps memory and time in bounds.",
        "Reduce it: a coarser mesh, fewer parts, a smaller stock or region, or a larger \
         tolerance.",
    ),
    // --- Strategies (`strategy::code`, `strategy::dropcutter`) ----------------------------------
    e(
        "nothing_to_cut",
        "Nothing to cut",
        "The operation removes no material: its geometry is empty or outside the stock, or its \
         depth range is empty.",
        "Check the operation's geometry part and selection, and its top and bottom heights.",
    ),
    e(
        "not_drilled",
        "Curves not drilled",
        "Some selected curves are not drilled: they are not circles, or their diameter is \
         outside the operation's hole diameters.",
        "Select only the holes to drill, or widen 'Hole diameters'.",
    ),
    e(
        "hole_smaller_than_tool",
        "Hole smaller than the tool",
        "A drawn hole is smaller than the tool that drills it, so it comes out larger than \
         drawn.",
        "Use a smaller tool for it, or leave it out of the selection.",
    ),
    e(
        "hole_larger_than_tool",
        "Hole larger than the tool",
        "A drawn hole is larger than the tool; it is drilled at the tool's diameter, not at the \
         drawn one.",
        "Use a tool of the hole's diameter, or cut the hole with a pocket or a profile.",
    ),
    e(
        "unreachable",
        "Region the tool cannot reach",
        "Part of the geometry is narrower than the tool (an inside corner, a slot), so material \
         stays there; the location shows where.",
        "Add an operation with a smaller tool for that region, or accept the leftover.",
    ),
    e(
        "rounded_cutter",
        "Roughing with a rounded cutter",
        "A ball or bull-nose end mill roughs like a flat end mill would and leaves its corner \
         radius and scallops on each level.",
        "Plan a finishing pass, or rough with a flat end mill.",
    ),
    e(
        "small_feature",
        "Feature smaller than the sampling",
        "Part of the part rises above a level over less than the strategy's sampling resolves; \
         the levels below cut it.",
        "Check the location; use a finer step or a finishing pass if the feature matters.",
    ),
    e(
        "off_part",
        "Passes beyond the part",
        "Stretches of the passes have no part beneath the cutter; there the cutter runs at the \
         bottom height.",
        "Limit the region to the part, or check the bottom height.",
    ),
    e(
        "held_at_bottom",
        "Held at the bottom height",
        "Where the part lies lower than the operation's bottom height, the tool tip rides on the \
         bottom height instead.",
        "Lower the bottom height if those areas should be finished too.",
    ),
    // --- Post-processor and toolpath program (`post::code`, `ir::code`) -------------------------
    e(
        "feed_limit",
        "Feed above the machine's limit",
        "A feed rate is above what the machine's axes or its cutting feed limit allow.",
        "Lower the operation's feeds, or correct the machine's limits if they are wrong.",
    ),
    e(
        "rpm_limit",
        "Spindle speed out of range",
        "The spindle speed is outside the machine's minimum and maximum rpm.",
        "Set the operation's spindle speed within the machine's range.",
    ),
    e(
        "envelope",
        "Outside the machine's travel",
        "A move reaches beyond an axis's travel with the setup's work offset: the machine would \
         run into its limits.",
        "Move the part or the work origin, use a smaller stock, or check the machine's travel.",
    ),
    e(
        "invalid_ir",
        "Internal program error",
        "The toolpath program breaks a rule of PathCraft's internal format. This is a PathCraft \
         bug; nothing was written.",
        "Report it with the job file.",
    ),
    e(
        "line_too_long",
        "G-code line too long",
        "A line of the program would be longer than the controller accepts.",
        "Shorten the names that go into the program's comments (job, operation, tool), and \
         report it.",
    ),
    e(
        "machine",
        "Machine definition does not fit",
        "The machine definition does not fit its controller or the post-processor (for example \
         M6 tool changes on a controller without M6, or no X, Y and Z axes).",
        "Choose another machine, or correct the machine file.",
    ),
    // --- Oracle findings (`oracle::report::code`) ------------------------------------------------
    e(
        "parse_error",
        "G-code not readable",
        "The G-code reader rejected a line (the finding names the reader's code, for example \
         E-ARC-RADIUS); a program that cannot be read cannot be judged.",
        "For PathCraft's own program this is a bug: report it. For another file, correct the \
         line named.",
    ),
    e(
        "unsupported_construct",
        "Depends on the controller's settings",
        "The program uses a construct whose effect depends on how the controller is configured \
         (path blending, G28/G30 reference moves), so what the machine does cannot be checked.",
        "Remove the construct; for PathCraft's own program, report it.",
    ),
    e(
        "gcode_warning",
        "G-code reader warning",
        "The reader read the line but warns about it (the finding names the reader's code); \
         the program is still written.",
        "Check the line named; for PathCraft's own program there is usually nothing to do.",
    ),
    e(
        "invalid_input",
        "Verification input not usable",
        "What the oracle was given is malformed: machine limits that are not numbers, bad tool \
         data, or a stock grid too large even when coarsened.",
        "Check the tool data and the machine's limits; use a smaller stock.",
    ),
    e(
        "preamble",
        "Program does not start safely",
        "The program does not set units, plane and absolute mode before its first move.",
        "For PathCraft's own program this is a bug: report it. For another file, put G21 (or \
         G20), G17 and G90 before the first move.",
    ),
    e(
        "feed_missing",
        "Cutting move without a feed rate",
        "A cutting move comes before any F word, so the machine would cut at an unknown feed.",
        "Set the operation's feeds; for another file, put an F word before the first G1, G2 or \
         G3.",
    ),
    e(
        "unknown_tool",
        "Tool number not in the job",
        "The program loads a tool number (T) that no tool of the job has.",
        "Add the tool to the job's tool library, or correct the operation's tool.",
    ),
    e(
        "envelope_span_only",
        "Travel checked by size only",
        "Where the work origin lies on the machine is not known, so the oracle could check only \
         that the program's extent fits the axes' travel, not where it lies.",
        "Make sure the work origin is set so the part fits the travel; a machine file with \
         `wcs_origin` allows the full check.",
    ),
    e(
        "rapid_contact",
        "Rapid move into material",
        "A rapid (G0) move would touch the stock. Rapids are checked as if the axes moved one \
         after another, at the lower of the two heights, as some controllers do.",
        "Raise the setup's clearance and safe Z, or use the 'full' retract.",
    ),
    e(
        "rapid_clearance",
        "Rapid below the safe height",
        "A rapid move across the part runs below the safe height, or a rapid descent stops less \
         than 1 mm above the stock.",
        "Raise Safe Z in the setup's clearance, or check the operation's top height.",
    ),
    e(
        "shank_contact",
        "Shank in the material",
        "The tool cuts deeper than its flute length, so its shank would rub the material.",
        "Use a tool with longer flutes, or reduce the depth.",
    ),
    e(
        "fixture_contact",
        "Tool hits a fixture",
        "The cutter, or the shank above it, touches a clamp or another fixture.",
        "Keep the toolpath away from the fixture (geometry, tabs, a smaller region) or move the \
         fixture, and check where it is placed.",
    ),
    e(
        "spindle_off_cut",
        "Cutting with the spindle off",
        "A feed move removes material while the spindle is not running.",
        "For PathCraft's own program this is a bug: report it. For another file, start the \
         spindle (M3 with S) before the cut.",
    ),
    e(
        "ramp_angle",
        "Entry too steep for the tool",
        "A move goes down into material more steeply than the tool's maximum ramp angle allows; \
         a tool that does not cut at its centre may not plunge at all.",
        "Use a ramp or helix entry with a smaller angle, set the tool's max ramp angle, or use \
         a centre-cutting tool.",
    ),
    e(
        "gouge",
        "Gouge into the part",
        "The cutter removes material of the finished part, deeper than the gouge tolerance \
         (0.01 mm): the part would be damaged.",
        "Locate it, then check the operation's bottom height and allowances, the tool's \
         diameter, and where the part sits in the stock.",
    ),
    e(
        "part_not_closed",
        "Part mesh has holes",
        "The part's mesh is not closed, so inside and outside cannot be told apart and gouges \
         cannot be checked.",
        "Repair the mesh (close its holes) in the program that made it and import it again.",
    ),
    e(
        "unexpected_leftover",
        "Material left over",
        "Material stays above the target surface (the part plus its allowance) by more than \
         the leftover tolerance; the location shows where.",
        "Check for unreachable regions, the step-over and the selection; add an operation with \
         a smaller tool if needed.",
    ),
    e(
        "grid_coarsened",
        "Checked on a coarser grid",
        "The stock is so large that the oracle checked it on a coarser grid than usual to stay \
         within its memory limit, so very small defects can be missed.",
        "Verify a smaller stock if fine detail matters.",
    ),
    e(
        "ignored_leftover",
        "Leftover in an ignored region",
        "Material is left inside a region the job declares as ignored; it is reported, not \
         counted as a defect.",
        "Nothing to do if the region is meant to be ignored.",
    ),
    // --- The G-code reader (`gcode::code`, in an oracle finding's `detail`) --------------------
    e(
        "E-PAREN",
        "Comment not closed",
        "A `(` comment is not closed before the end of the line, or is nested in another.",
        "Close the comment on the same line.",
    ),
    e(
        "E-PERCENT",
        "Program end mark missing",
        "The program opens with `%` but has no closing `%`.",
        "Add the closing `%`, or remove the opening one.",
    ),
    e(
        "E-NUM",
        "Malformed number",
        "A number has no digits or two decimal points.",
        "Correct the number on the line named.",
    ),
    e(
        "E-WORD",
        "Unknown word",
        "A letter is not a G-code word, or has no value after it.",
        "Correct or remove the word.",
    ),
    e(
        "E-DUPWORD",
        "Word given twice",
        "A letter appears twice on one line, or two codes of one group (two motion G codes, two \
         spindle M codes), or more than four M words.",
        "Split the line or remove the duplicate.",
    ),
    e(
        "E-UNSUPPORTED",
        "Code not supported by the controller",
        "The controller's dialect does not support this G or M code.",
        "Use a code the controller supports, or check the machine's controller dialect.",
    ),
    e(
        "E-G0G1",
        "Two motions on one line",
        "A line combines a non-modal code that uses axis words (G28, G53, …) with a motion that \
         also uses them.",
        "Put them on separate lines.",
    ),
    e(
        "E-G80AXIS",
        "Axis words after cancelling a cycle",
        "Axis words follow while G80 (no motion mode) is active.",
        "Give a motion code (G0, G1) with the axis words.",
    ),
    e(
        "E-ARC-NOOFFSET",
        "Arc without centre",
        "An arc (G2/G3) has no in-plane centre offset (I, J or K).",
        "Give the arc's centre offsets.",
    ),
    e(
        "E-ARC-RADIUS",
        "Arc end not on its circle",
        "The arc's start and end lie at different distances from its centre, beyond the \
         tolerance.",
        "Correct the arc's end point or centre.",
    ),
    e(
        "E-ARC-R",
        "Radius arc without an end",
        "An R-format arc has no end point in its plane, or ends where it starts.",
        "Give the end point, or use centre offsets for a full circle.",
    ),
    e(
        "E-ARC-P",
        "Arc turns not supported",
        "A P word (number of turns) on G2/G3, which this controller does not support.",
        "Write the turns as separate arcs.",
    ),
    e(
        "E-ARC-ROTARY",
        "Arc with a rotary axis",
        "An arc line also moves a rotary axis, which is not supported.",
        "Move the rotary axis on its own line.",
    ),
    e(
        "E-INVTIME-F",
        "Inverse-time move without F",
        "In inverse-time feed mode (G93) every move needs its own F word, and this one has none.",
        "Give the move an F word, or use G94.",
    ),
    e(
        "E-FEED",
        "Feed rate not set",
        "A cutting move runs with no feed set, or with F0.",
        "Set a positive F before the move.",
    ),
    e(
        "E-G53",
        "Machine coordinates in the wrong mode",
        "G53 (machine coordinates) without G0 or G1, or while cutter compensation is on.",
        "Use G53 only with G0 or G1 and without compensation.",
    ),
    e(
        "E-COMP",
        "Cutter compensation",
        "The program uses cutter radius compensation (G41/G42), which cannot be checked.",
        "Generate the program with the tool's path already offset, without G41/G42.",
    ),
    e(
        "E-UNITS-MID",
        "Units changed during the program",
        "G20/G21 changes the units after motion has started.",
        "Set the units once, before the first move.",
    ),
    e(
        "E-WCS-MID",
        "Work offset changed during the program",
        "The work offset (G54…) changes after motion, so where the tool is cannot be known.",
        "Split the program per work offset, or set it before the first move.",
    ),
    e(
        "E-CONSTRUCT",
        "Program construct not supported",
        "The line uses parameters (`#`), expressions (`[ ]`), O-word subroutines or checksums, \
         which this version does not read.",
        "Post the program without macros or subroutines.",
    ),
    e(
        "E-REFPOS",
        "Motion after a reference move",
        "A move follows G28/G30, which go to a position stored in the controller, so where the \
         tool is cannot be known.",
        "Avoid G28/G30 within the program, or end the program after them.",
    ),
    e(
        "E-VALUE",
        "Value out of range",
        "A word's value is not allowed: a negative F or S, a T that is not a whole number, G4 \
         without P, M6 without T.",
        "Correct the value on the line named.",
    ),
    e(
        "E-LIMIT",
        "Program too large to read",
        "A line, the number of lines or the number of moves is above the reader's limit.",
        "Split the program into smaller files.",
    ),
    e(
        "W-NOUNITS",
        "Units not set before motion",
        "A move comes before any G20 or G21, so the controller's default units apply.",
        "Put G21 (mm) or G20 (inch) at the start.",
    ),
    e(
        "W-NOARCMODE",
        "Arc centre mode not set",
        "Arcs come before G90.1 or G91.1 on a controller whose default differs between setups.",
        "Set the arc centre mode at the start.",
    ),
    e(
        "W-G28",
        "Reference move",
        "The program uses G28, G30, G28.1 or G30.1, which depend on positions stored in the \
         controller.",
        "Avoid them in the program; move to explicit positions instead.",
    ),
    e(
        "W-RARC",
        "Radius arc near a half or full circle",
        "An R-format arc spans nearly 180° or 360°, where tiny rounding moves its centre a lot.",
        "Use centre offsets (I, J) for such arcs.",
    ),
    e(
        "W-LONGLINE",
        "Line longer than the controller's limit",
        "A line is longer than the controller accepts (256 characters by the standard).",
        "Shorten the line, for example its comment.",
    ),
    e(
        "W-NDIGITS",
        "Long line number",
        "An N word has more than 5 digits.",
        "Renumber the lines or leave the line numbers out.",
    ),
    e(
        "W-AFTEREND",
        "Content after the program end",
        "Lines follow M2/M30 or the closing `%`; the controller does not run them.",
        "Remove them, or move them before the end.",
    ),
    e(
        "W-BLOCKDEL",
        "Optional lines",
        "Lines start with `/` (block delete): whether they run depends on a switch on the \
         controller.",
        "Make sure the switch is set as the program expects, or remove the `/`.",
    ),
    e(
        "W-M7M8",
        "Two coolant codes on one line",
        "M7 and M8 are on one line; controllers differ on which wins.",
        "Put them on separate lines or use one of them.",
    ),
    e(
        "W-PATHCTL",
        "Path blending mode",
        "G61.1 or G64 (or G61 where it is not exact path) lets the controller round corners, \
         which depends on its configuration.",
        "Remove the code if the exact path matters.",
    ),
    e(
        "W-UVW",
        "U, V or W word ignored",
        "A U, V or W word was ignored.",
        "Remove it, or use a machine with those axes.",
    ),
    e(
        "W-PCTCOMMENT",
        "Line read as a comment",
        "A line starting with `%` and text was read as a comment.",
        "Make it a `( … )` comment.",
    ),
    e(
        "W-ARC-OFFPLANE",
        "Arc offset off its plane ignored",
        "The arc has a centre offset along the axis normal to its plane; it was ignored.",
        "Remove the offset word.",
    ),
    e(
        "W-LIMIT",
        "More warnings than listed",
        "The reader found more warnings than it lists; the rest are counted.",
        "Fix the listed warnings first and verify again.",
    ),
];
