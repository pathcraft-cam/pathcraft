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
//!
//! **Plain words** (M2b.11). A front end for people shows a message as a headline (the
//! explanation's `title`), its cause ([`cause`]) and what to do, and folds the code, the
//! command, the location and the message as reported into details. The cause is the message
//! itself when it is in plain words ([`is_plain`]: sizes, places and values, not command ids,
//! parameters or the job format's internals), shown with [`display_text`] (numbers rounded to
//! 0.01, paths cut to their file names); otherwise the explanation's `meaning`. The 25 codes
//! met most often (chosen from the tests, the corpus runs and the UI review's walkthroughs,
//! architecture §9.1) have copy written for people who run CNC machines, which a test keeps
//! plain. Nothing is dropped: the details keep the message exactly as reported.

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
    "PathCraft could not make the change",
    "PathCraft put together a change to the job that the job format does not accept (an entry \
     it does not know, or a value not in its list), so nothing was changed. In the desktop app \
     this is a fault in PathCraft, not in your files.",
    "Report it with the details, and meanwhile try another way (for a part, save it under \
     another file ending). From a script or an agent, correct the value the details name.",
);

/// What a front end for people shows as the cause of a message (the module's "Plain words"):
/// the message as [`display_text`] shows it when it is in plain words ([`is_plain`]),
/// otherwise the meaning of its explanation `x`; a message without one is shown as it is.
pub fn cause(x: Option<&Explanation>, message: &str) -> String {
    match x {
        Some(x) if message.trim().is_empty() || !is_plain(message) => x.meaning.to_owned(),
        _ => display_text(message),
    }
}

/// Words that mark a message as written for the caller of a command, not for people: the job
/// format's and its reader's terms, a list of parameters, a count with `(s)`.
const TECHNICAL: [&str; 13] = [
    "`",
    "(s)",
    "params",
    "pointer",
    "schema",
    "variant",
    "expected one of",
    "missing field",
    "unknown field",
    "invalid type",
    "null",
    "column",
    "serde",
];

/// The first word of the registry's command ids (`job.save`, `part.import`, …).
const COMMAND_AREAS: [&str; 10] = [
    "job", "part", "op", "toolpath", "gcode", "sim", "view", "machine", "command", "ui",
];

/// File endings, which follow a dot as a command's verb does (`part.stl` is a file).
const FILE_ENDINGS: [&str; 10] = [
    "stl", "step", "stp", "dxf", "svg", "json", "nc", "ngc", "png", "txt",
];

/// Whether `message` is in plain words: no command id (`job.save`), no JSON pointer into the
/// job (`/setups/0/stock`) and none of the format's or its reader's terms ([`TECHNICAL`]). A
/// file's path is plain.
pub fn is_plain(message: &str) -> bool {
    let lower = message.to_lowercase();
    if TECHNICAL.iter().any(|t| lower.contains(t)) {
        return false;
    }
    !lower.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.');
        is_command_id(w) || is_pointer(w)
    })
}

fn is_command_id(word: &str) -> bool {
    word.split_once('.').is_some_and(|(area, verb)| {
        COMMAND_AREAS.contains(&area)
            && !verb.is_empty()
            && verb.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            && !FILE_ENDINGS.contains(&verb)
    })
}

/// A path into a value (`/setups/0/stock`): two or more steps and no file ending.
fn is_pointer(word: &str) -> bool {
    word.starts_with('/') && word.matches('/').count() >= 2 && file_ending(word).is_none()
}

/// The ending of the last step of a path (`stl` of `/w/part.stl:`), if it has one.
fn file_ending(word: &str) -> Option<&str> {
    let last = word.rsplit(['/', '\\']).next()?;
    let (stem, ending) = last
        .trim_end_matches([':', ',', ';', ')'])
        .rsplit_once('.')?;
    (!stem.is_empty() && !ending.is_empty() && ending.chars().all(char::is_alphanumeric))
        .then_some(ending)
}

/// `message` for people to read: absolute paths of files cut to the file's name, decimal
/// numbers rounded to 0.01 (a smaller one to two significant digits), the first word
/// capitalised and a full stop at the end. The message as reported stays in the details.
pub fn display_text(message: &str) -> String {
    let words: Vec<String> = message.trim().split(' ').map(file_name_of).collect();
    let text = round_numbers(&words.join(" "));
    let mut out = String::with_capacity(text.len() + 1);
    // A word, not a name such as `broken.stl:` or `T1`.
    let first_is_word = text.split(' ').next().is_some_and(|w| {
        let w = w.trim_end_matches([',', ':', ';', '?', '!', '.']);
        !w.is_empty() && w.chars().all(char::is_alphabetic)
    });
    let mut chars = text.chars();
    if let Some(c) = chars.next() {
        if first_is_word {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        out.extend(chars);
    }
    if !out.is_empty() && !out.ends_with(['.', '!', '?', '…']) {
        out.push('.');
    }
    out
}

/// A word that is an absolute path of a file (`/w/plate.dxf:`, `C:\parts\plate.dxf`) as the
/// file's name, with what came before and after it (`(plate.dxf:`); any other word as it is.
fn file_name_of(word: &str) -> String {
    let start = word
        .find(|c: char| !matches!(c, '(' | '"' | '\''))
        .unwrap_or(0);
    let (lead, path) = word.split_at(start);
    let drive = path.get(1..3) == Some(":\\") || path.get(1..3) == Some(":/");
    let separators = path.matches(['/', '\\']).count();
    if !(path.starts_with('/') || drive) || separators < 2 || file_ending(path).is_none() {
        return word.to_owned();
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    format!("{lead}{name}")
}

/// Every decimal number of `text` with more than two decimals, rounded for display
/// ([`rounded`]); digits that are part of a word, a version (`1.2.3`) or an integer stay.
pub fn round_numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
    let digit = |c: Option<&char>| c.is_some_and(char::is_ascii_digit);
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let before = i.checked_sub(1).and_then(|p| chars.get(p));
        if !c.is_ascii_digit() || word(before) || before == Some(&'.') {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while digit(chars.get(j)) {
            j += 1;
        }
        let mut end = j;
        if chars.get(j) == Some(&'.') && digit(chars.get(j + 1)) {
            end = j + 1;
            while digit(chars.get(end)) {
                end += 1;
            }
        }
        let run: String = chars.get(i..end).unwrap_or_default().iter().collect();
        let after = chars.get(end);
        let clean = !word(after) && !(after == Some(&'.') && digit(chars.get(end + 1)));
        let decimals = end.saturating_sub(j + 1);
        match run.parse::<f64>() {
            Ok(x) if end > j && clean && decimals > 2 => out.push_str(&rounded(x)),
            _ => out.push_str(&run),
        }
        i = end;
    }
    out
}

/// `x` to 0.01, or to two significant digits below 0.01 (0 below 0.000001), without trailing
/// zeros: `416.00000000000006` is `416`, `29.801` is `29.8`, `0.0025` stays.
pub fn rounded(x: f64) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    let a = x.abs();
    if a != 0.0 && a < 1e-6 {
        return "0".to_owned();
    }
    let mut decimals = 2usize;
    let mut scaled = a * 100.0;
    while a != 0.0 && scaled < 10.0 && decimals < 7 {
        scaled *= 10.0;
        decimals += 1;
    }
    if a >= 0.01 {
        decimals = 2;
    }
    let s = format!("{x:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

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
        "Request refused",
        "A value PathCraft was asked to work with is missing, of the wrong kind or out of range, \
         so nothing was done. In the desktop app this is a fault in PathCraft, not in your job.",
        "Report it with the details. From a script or an agent, correct the value the details \
         name.",
    ),
    e(
        "invalid_job",
        "Problem in the job",
        "The job, or the change to it, breaks one of the job's rules, so nothing was changed. Each \
         problem is listed with the field it is about.",
        "Go to each problem's field, correct it, and apply again.",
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
        "invalid_machine",
        "The machine is not valid",
        "The machine definition, or the machine as an edit would leave it, is not a \
         pathcraft.machine/1 machine: an axis whose travel ends before it starts, an axis \
         missing from the kinematic chain, a spindle whose lowest speed is above its highest, \
         a feed limit that is not above 0, or a controller dialect this build has no post \
         for. Every problem is listed with its place; nothing was stored.",
        "Go to each problem's field, correct it, and apply again.",
    ),
    e(
        "machine_in_use",
        "The open job is on this machine",
        "The machine was not removed from the machine library, because the job that is open \
         names it and could no longer be calculated without it.",
        "Choose another machine for the job, or put the machine into the job (Edit machine \
         in the job), then remove it.",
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
        "tool_synced",
        "Tool refreshed from its library",
        "A tool of the job is linked to a tool of a tool library, and the library tool had \
         another value than the job's copy. The job's copy took the library's value; the \
         message names the tool, the value and both numbers.",
        "Check the change, then calculate the job again: a changed tool changes the program. \
         Undo takes the refresh back.",
    ),
    e(
        "library_missing",
        "Tool library not on this computer",
        "Tools of the job name a tool library that is not among this computer's libraries. \
         The job keeps its own copies of those tools and plans from them as before.",
        "Nothing to do to run the job. To refresh the tools from their library, put the \
         library file into the configuration directory's tool-libraries folder.",
    ),
    e(
        "library_tool_missing",
        "Tool not in its library any more",
        "A tool of the job is linked to a library tool that the library does not hold (it \
         was removed or renamed there). The job keeps its own copy.",
        "Nothing to do to run the job. Save the job's tool to the library again to link it.",
    ),
    e(
        "tool_not_synced",
        "Tool not refreshed from its library",
        "The library's tool differs from the job's copy, but the job would not be valid \
         with it (for example, an operation cannot cut with its new cutter), so the job \
         kept its copy. The message gives the reason.",
        "Change the operation or the library tool so that they fit, then refresh again.",
    ),
    e(
        "import_failed",
        "Part file not readable",
        "The file is not a valid STL, STEP, 3MF, DXF or SVG file, or uses something PathCraft \
         cannot read yet; the message says what and where.",
        "Open the file in the program that made it, export it again (a DXF with lines, arcs and \
         polylines), and import it again.",
    ),
    e(
        "io",
        "File cannot be opened or saved",
        "The file is not there, or the folder or its permissions do not allow reading or writing \
         it.",
        "Check the file's name and folder, and that you may write there; a typed path starts at \
         the drive or at /.",
    ),
    e(
        "part_changed",
        "The part file has changed",
        "The part file's content (its SHA-256) is not what the job recorded when the part was \
         imported, so the job may now describe another shape.",
        "If the new file is the one you want, select the part and choose Replace file… (the \
         command part.replace) so the job records it and keeps its operations; otherwise restore \
         the original file.",
    ),
    e(
        "face_lost",
        "A picked face is not in the new file",
        "The part reads another file, and that file has no face (or edge) with exactly the shape \
         of this picked one, or the old file was not there to compare. The face left the \
         operation's selection.",
        "If the operation still needs it, choose the face again in the operation's editor with \
         Select geometry. Undo takes the replacement back.",
    ),
    e(
        "selection_lost",
        "An operation lost all its picked faces",
        "The part reads another file that has none of the faces, edges, curves or regions the \
         operation had selected. So that nothing is cut where nobody chose, the operation was \
         switched off and its selection set to all of the part.",
        "Choose the operation's geometry again with Select geometry, then switch it on (In \
         program). Undo takes the replacement back.",
    ),
    e(
        "curve_lost",
        "A selected curve is not in the new drawing",
        "The part reads another drawing, and that drawing has no curve (or region) exactly like \
         this selected one, or the old drawing was not there to compare. It left the \
         operation's selection; curves are otherwise known only by their order in the file, \
         which another drawing does not keep.",
        "If the operation still needs it, choose it again in the operation's editor with Select \
         geometry. Undo takes the replacement back.",
    ),
    e(
        "faces_carried",
        "Picked faces kept",
        "The part's new file has these selected faces, edges, curves and regions unchanged \
         (a face triangle for triangle, a curve vertex for vertex), so the operations still \
         select them.",
        "Nothing to do.",
    ),
    e(
        "selection_stale",
        "The faces were chosen in another file",
        "The operation's faces were chosen in the part file as it was then. A face is known only \
         by its number in that file, and the part now reads another file, where the same numbers \
         may be other faces. So nothing is cut from them: an operation in the program is \
         refused, and one that is switched off (Replace file… leaves it so) stays off and \
         cannot be switched on.",
        "In the operation's editor, choose its faces again with Select geometry and apply, then \
         switch it on; or set its Selection to All of the part where the operation takes that. \
         In a job file, set the operation's select to all, or to the faces of the new file with \
         that file's sha256 as faces_sha256.",
    ),
    e(
        "bounding_box",
        "Part size",
        "What the import read: how many triangles or curves the part has, and its size in mm.",
        "Check that the size is what you expect. A part 25.4 times too small or too large was read \
         in the wrong units: an STL states none, so set the part's units_in_file (in the app, \
         Units in file in the part's inspector).",
    ),
    e(
        "import_warning",
        "Part of the file was skipped or repaired",
        "PathCraft read the file but left out or repaired something (an entity it cannot use, a \
         gap, a triangle without area); the message says what.",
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
        "Checked against this part",
        "The finished shape PathCraft compares the cut stock with for this setup: the setup's \
         verify part, or the part its operations machine.",
        "Check that it is the part you want to make; otherwise choose it under 'Verify against \
         part' in the setup.",
    ),
    e(
        "engagement_not_measured",
        "Engagement target not checked on a rotary setup",
        "The operation promises a radial engagement (how far round the cutter is in the \
         material), and the verifier measures the engagement on table setups only. On a setup \
         that turns the part on a rotary axis the program is checked for gouges, collisions, \
         rapids and leftover as usual, but nothing checks that it keeps the target.",
        "Check the operation's stepover and feed yourself, or machine it in a table setup.",
    ),
    e(
        "feed_limited",
        "Feed lowered to the machine's limits",
        "Some moves of the operation run slower than its programmed feed, because at that feed \
         an axis would exceed the machine's axis feed limit, a move down the tool axis would \
         exceed the machine's plunge limit, or a move sped up by feed modulation would exceed \
         the machine's cutting feed limit. Steep moves of 3D operations are the usual case. \
         The program is still verified; it only takes longer.",
        "Nothing is required. For a program that runs as written, program feeds within the \
         limits, or raise the machine's axis, plunge or cutting feed limits if the machine \
         allows it.",
    ),
    e(
        "feed_scale_bound",
        "Feed modulation reached its limit",
        "Feed modulation sets each move's feed from how much of the tool cuts, so that the \
         thickest chip stays the one of the stepover. Some moves would need a feed outside 0.2 \
         to 3 times the cut feed: either they cut so much that they run at 0.2 times it with a \
         thicker chip (a warning), or they cut little or nothing and run at 3 times it (an \
         info). The message gives their number and where the first one starts.",
        "For a thicker chip: use a larger stepover or a lower cut feed. For the fast moves \
         nothing is required.",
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
        "Opening or starting another job would lose the changes to the open job that are not saved \
         yet.",
        "Save the job first, or answer Don't save when PathCraft asks.",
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
        "nest_layout",
        "Parts placed too close",
        "Placed parts overlap, lie on a clamp, keep-out or flaw, or come closer than the room the \
         tool needs plus the nesting gap. Nesting never stores such a layout. A layout placed by \
         hand where parts overlap or come closer than the tool's diameter is not machined, since \
         a cut around one part would go into the other; one that is only short of the gap is \
         machined with a warning.",
        "Nest the setup again, or move the parts the message names apart.",
    ),
    e(
        "does_not_fit",
        "Parts do not fit on the stock",
        "Nesting found no place on the stock for the parts the message names, with the room the \
         tool needs around each and clear of clamps, keep-outs and flaws. Nothing was changed.",
        "Use a larger stock, fewer copies, more allowed turns or a smaller gap, or try a larger \
         search budget or another seed.",
    ),
    e(
        "font_missing",
        "Font not found",
        "Engraved text names a font by its file stem, and PathCraft found no such font: it is \
         none of the 17 single-line fonts built in (HersheySans1 and the others the message lists), \
         and no font directory is set (PATHCRAFT_FONTS_DIR) or it holds neither `<stem>.svg` \
         nor `<stem>.jhf`.",
        "Use a built-in font's name, or set PATHCRAFT_FONTS_DIR to the directory of your \
         single-line fonts and check that the text's `font` is a file's name there without its \
         extension.",
    ),
    e(
        "font_invalid",
        "Font does not read",
        "The font file of engraved text is not a single-line font PathCraft reads (an SVG 1.1 \
         font or a Hershey `.jhf` font), or the stem has both an `.svg` and a `.jhf` file, so \
         which one is meant is unclear.",
        "Check the file the message names, or keep one file of the stem.",
    ),
    e(
        "glyph_missing",
        "Font has no letter for a character",
        "The engraved text holds characters its font has no glyph for, or whose glyph draws no \
         stroke (only points or moves), named in the message. Nothing is engraved rather than a \
         text with letters missing.",
        "Remove or replace those characters, or choose a font that draws them.",
    ),
    e(
        "text_off_stock",
        "Text runs off the stock",
        "Part of the engraved text lies outside the stock's outline, so those letters are cut in \
         the air or not at all. The message gives the text's extent and the stock's.",
        "Move the text (`at`), make it smaller (`size`, `spacing`), shorten it, or change its \
         alignment so the whole line lies on the stock.",
    ),
    e(
        "verification_failed",
        "Program failed verification: nothing was written",
        "PathCraft's check of the G-code found at least one problem that makes the program unsafe \
         (a gouge, a rapid move into material, a move beyond the machine's travel), so no file \
         was written.",
        "Open the findings: each names its place. Fix the operation or setup it points to and \
         calculate again.",
    ),
    e(
        "no_stock_model",
        "No stock to show",
        "The oracle built no model of the stock for this program, so there is nothing to draw \
         or play back. The findings that come with it say why, for example a grid too large \
         for its cell size.",
        "Read the findings that come with it and change what they name; a smaller stock, or a \
         coarser cell, can be modelled.",
    ),
    e(
        "disabled",
        "Operation switched off",
        "The operation is disabled, so it was not calculated and is not in the program.",
        "Tick 'Enabled' in the operation's editor to include it.",
    ),
    e(
        "face_kinds",
        "Faces not classified",
        "A rotary setup's operations each machine along an axis of their own, so the part's \
         faces are not marked as floors, walls or slopes for any one axis.",
        "Pick faces in a setup on the table, or choose the operation's geometry without picking \
         faces.",
    ),
    e(
        "job_frame",
        "Shown in the job's frame",
        "The job has no setup yet, so there is no stock and no workpiece frame; the parts are \
         shown where the job places them.",
        "Add a setup: its stock and coordinate origin are shown as soon as it has them.",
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
        "lines_not_attributed",
        "Lines not linked to operations",
        "The G-code files are not exactly the program this job makes for the setup (edited, \
         from another program, or the job changed since), so PathCraft cannot tell which \
         operation wrote which line. They are verified all the same; the tool's engagement is \
         given for the whole program instead of per operation.",
        "Nothing to do. To see it per operation, verify the program the job writes now.",
    ),
    e(
        "region_unsupported",
        "Thread region not drawn",
        "The oracle judged a thread mill's moves on the thread region's finer stock, but could \
         not give that stock for the picture (it would need more memory than its limit, or a cap \
         stopped it), so the region is drawn from the coarser stock around it and the thread does \
         not show.",
        "Nothing is wrong with the program; simulate fewer threads at once to see them.",
    ),
    e(
        "playback_by_feed",
        "Playback timed by feed",
        "The program has no cycle-time estimate (feed per revolution, a feed move that turns a \
         rotary axis, or a reference return), so the simulation plays each move for its length \
         over its programmed feed and rapids at the machine's rapid estimate, without \
         acceleration or corners.",
        "Nothing to do; the times shown are a rough guide.",
    ),
    e(
        "session_reset",
        "Session cleared after an internal error",
        "After an internal error PathCraft cleared the parts and programs it had loaded; the \
         open job and its undo history are kept.",
        "Calculate again; the parts are read again from their files.",
    ),
    e(
        "cancelled",
        "Cancelled",
        "The command was stopped before it finished, because you cancelled it. It changed \
         nothing and wrote nothing: the job, its programs and its files are as they were.",
        "Nothing to do; run it again when you want its result.",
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
        "The job, machine or tool file is damaged or not a PathCraft file of its kind: a character \
         out of place, an entry PathCraft does not know, or a value of the wrong kind, at the \
         line given.",
        "Correct the file at that line in a text editor, or make it again in PathCraft.",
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
        "A value breaks its rule: a size of zero or less, a bottom above the top, a feed of 0, an \
         angle out of range; the message names the rule.",
        "Go to the field and enter a value in the range the message gives.",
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
        "Something it names is missing",
        "A field names a tool, part, setup or machine the job does not have: an operation's tool \
         or part, a setup's verify part or stock part, the job's machine.",
        "Choose one that exists, or add the missing tool, part or machine.",
    ),
    e(
        "unsupported_axis_mode",
        "Needs axis motion this version does not machine",
        "The job or program asks for motion this version does not machine: a tilted tool on a \
         table setup, a tool axis that turns while it cuts on a setup or machine without the \
         rotary axis for it, a thread on a setup held on a rotary axis, or an \
         axis the machine does not have. This version machines with a vertical tool on 3 axes, \
         and on a rotary axis: at fixed index angles (each operation at its own angle, the part \
         turned between operations), a drawing wrapped onto the cylinder, and roughing and \
         finishing around the axis. Of the last three, a program is written only where the \
         rotary axis turns in rapid moves alone (wrapped drilling): one that turns it while \
         cutting needs inverse-time feed (G93), which no controller profile of this version \
         writes, and stops as unsupported.",
        "On a table setup keep the tool vertical; on a rotary setup give each operation an index \
         angle, wrap its drawing, or rough or finish around the axis; or choose a machine with the axes \
         the program uses.",
    ),
    e(
        "unsupported",
        "Not supported yet",
        "What was asked for is valid, but this version of PathCraft cannot do it yet (for example \
         a cutter an operation cannot use yet). Nothing was left out without saying so.",
        "Choose one of the supported options the message names (often a flat end mill), or wait \
         for a version that handles it.",
    ),
    e(
        "ignored_field",
        "A field the operation does not use",
        "The operation has a field its kind does not read (a step down on a drill, a lead feed \
         on a facing). It would have no effect, so the job is refused rather than read as if \
         it did.",
        "Remove the field the message names from the operation.",
    ),
    e(
        "too_large",
        "Too large",
        "A number of triangles, curves, moves or cells, or a file's size, is above PathCraft's \
         limit, which keeps memory and time in bounds.",
        "Make it smaller: a coarser mesh, fewer parts, a smaller stock or region, or a larger \
         tolerance.",
    ),
    // --- Strategies (`strategy::code`, `strategy::dropcutter`) ----------------------------------
    e(
        "nothing_to_cut",
        "Nothing to cut",
        "The operation removes no material: its shape is empty or outside the stock, its top \
         and bottom heights leave no depth to cut, or the earlier operations of the setup \
         already removed everything it would cut.",
        "Check the operation's part and selection, and its top and bottom heights; an operation \
         whose work the earlier ones did can be disabled.",
    ),
    e(
        "cleared_levels",
        "Cleared levels skipped",
        "A pocket skips its top levels where the earlier operations of the setup left no \
         material within the tool's reach, so it does not cut air there. The message names the \
         levels, or why every level is cut.",
        "Nothing to do; the program is shorter. Reorder or disable operations if a pocket should \
         cut those levels itself.",
    ),
    e(
        "not_drilled",
        "Curves not drilled",
        "Some selected curves are not drilled: they are not circles, or their diameter is \
         outside the operation's hole diameters.",
        "Select only the holes to drill, or widen 'Hole diameters'.",
    ),
    e(
        "not_threaded",
        "Curves not threaded",
        "Some selected curves are not threaded: they are not circles, or their diameter is \
         outside the operation's diameter range.",
        "Select only the holes or bosses to thread, or widen the diameter range.",
    ),
    e(
        "thread_profile",
        "The thread's profile",
        "The thread's minor and pitch diameters from the ISO 68-1 basic profile of its major \
         diameter and pitch, the circle the tool's centre runs on at full depth and the helix's \
         lead angle, for checking against a drawing.",
        "Nothing to do; compare the diameters with the drawing's thread.",
    ),
    e(
        "hole_smaller_than_tool",
        "Hole smaller than the tool",
        "A selected hole is smaller than the tool that would drill it, so it would come out \
         larger than drawn; the operation is refused before anything is calculated.",
        "Choose a tool no larger than the hole, or leave the hole out of the selection or the \
         operation's diameter range.",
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
        "Tool too large for a region",
        "Part of the shape is narrower than the tool (an inside corner, a slot), so material stays \
         there; the place is marked.",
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
        "edge_pass_reduced",
        "Stock-edge pass shortened",
        "A Z-level pockets each level up to the stock's outline, so its outermost pass runs along \
         the stock edge; where the pass inside it already reaches the edge, the edge pass is left \
         out, or cut only at the stock's corners, where the pass inside leaves a sliver.",
        "Nothing to do; the stock is cleared to its edge and corners as before.",
    ),
    e(
        "sliver_passes",
        "Small passes left out",
        "Offsetting a Z-level's region can leave small closed passes, such as one in a corner \
         between two larger ones; where the level's other passes cut all the material such a \
         pass would, it is left out, with its entry and retract.",
        "Nothing to do; the level is cleared as before.",
    ),
    e(
        "small_leftover",
        "Leftover crumbs left",
        "A rest operation clears what earlier operations left, but leaves pieces smaller than \
         0.1 mm² in plan uncut; the largest is marked.",
        "Check the location; such crumbs usually come off with the finishing pass.",
    ),
    e(
        "engagement_limited",
        "Left to keep the engagement target",
        "Adaptive clearing left material its tool reaches, because cutting it would load the \
         tool more than the engagement target allows: the walls' corners keep a small corner \
         radius, and a place too narrow for a loop is not cut. The place is marked.",
        "Take it with a finishing or rest operation, or with a smaller tool; a larger engagement \
         target leaves less.",
    ),
    e(
        "no_tab",
        "A part without a tab",
        "An outside profile with tabs goes around several regions that are closer together \
         than the tool. This region has other regions on every side, so no path runs along it \
         and it gets no tab; only the uncut material between the regions holds it.",
        "Move the parts at least a tool diameter apart, or hold this part another way.",
    ),
    e(
        "faces_differ",
        "Value differs from the picked faces",
        "The operation's own value (its side, width or bottom, or the angle of a chamfer's \
         tool) is not the one the faces you picked on the part give. Where your value only \
         leaves material uncut, the operation runs with it, and the message names the faces' \
         value. A value that would cut into the part is an error instead.",
        "Keep your value if you meant it, or set the field, or choose the tool, to match the \
         faces.",
    ),
    e(
        "tab_not_bridged",
        "Parts not joined to the stock",
        "At the top of the tabs, the named parts are not connected to the stock around the cut. \
         A tab's width is the span of the path left uncut, and the tool cuts its radius into \
         it from either end, so a tab no wider than the tool keeps a piece of the wall but no \
         bridge. A tab also joins nothing where it faces another part's tab or where another \
         path cuts the stock behind it.",
        "Make the tabs wider than the tool diameter, use more tabs, or move the parts further \
         apart.",
    ),
    e(
        "cut_width",
        "Width of the engraved line",
        "An engraving's line is as wide as its cutter is at the engraving depth: an end mill's \
         diameter, and for a V-bit or an engraver the width of its cone at that depth, which \
         grows with the depth. The message gives the width at the top of the material.",
        "Nothing to correct. For a narrower line engrave less deep or use a sharper or finer \
         cutter; for a wider one go deeper or use a larger cutter.",
    ),
    e(
        "depth_limited",
        "Carving depth limited",
        "The region is wider here than the V-bit can carve to its walls: the depth stops at the \
         bit's cutting depth, or at the operation's bottom height when that is higher. The tool \
         follows the centre line at that depth, and the walls beside it are reported as not \
         reached.",
        "Use a wider or blunter V-bit, or make the region narrower.",
    ),
    e(
        "inlay_interference",
        "Inlay plug does not fit its pocket",
        "Turned over into its pocket, the plug's material stands past the pocket's walls by more \
         than the verifier's gouge tolerance, so the two cannot be glued together. A V-bit with a \
         flat tip causes this at the corners: it rounds the pocket's corners and leaves the \
         plug's sharp.",
        "Carve the pocket and the plug with a sharp V-bit, or round the design's corners.",
    ),
    e(
        "inlay_fit",
        "How the inlay plug fits",
        "An inlay's plug fits its pocket: the message gives the smallest gap between their walls, \
         and how far the plug's face and its board sit above the pocket's floor and board.",
        "Nothing to do.",
    ),
    e(
        "deeper_than_flutes",
        "Walls deeper than the flutes",
        "The operation cuts deeper than the tool's flutes reach, so the shank runs below the \
         top of the material. In Z-level roughing a shank as wide as the cut clears walls that \
         slope away above each level, but rubs a wall that stands vertical above a level (a \
         warning); a shank narrower than the cut, a reduced neck, may pass where the flutes cut \
         (an info). The verifier checks whether the shank touches the walls or the stock. A 2D \
         operation's walls are vertical, so there a shank as wide as the cut is refused.",
        "Nothing to correct if the verifier passes. Otherwise use a tool with longer flutes or a \
         reduced neck, or cut less deep.",
    ),
    e(
        "bevels_meet",
        "Bevels cut a wall's top away",
        "A wall between bevelled edges (a rib, a thin wall between two pockets, a sharp corner) \
         is narrower than the bevels cut into it, so they meet and the wall ends lower than the \
         edge; the place, the wall's width and the drop are given.",
        "Use a narrower bevel, leave the thin wall out of the selection, or accept the lower \
         top.",
    ),
    e(
        "fill_gaps",
        "Raster lines further apart than the spot",
        "A laser fill's lines lie further apart than the laser's spot is wide, so strips between \
         them stay unburnt; their width is given.",
        "Set `spacing` to at most the spot diameter, or leave it unset: the default, half the \
         spot, burns the whole region.",
    ),
    e(
        "not_filled",
        "Open curves are not filled",
        "A laser fill of the whole drawing fills its closed regions; the drawing's open curves \
         enclose nothing and are not filled. The count and the first curve are given.",
        "Burn the open curves with a `laser_line` operation, or close them in the drawing.",
    ),
    e(
        "focus_slope",
        "Surface too steep for the Z axis at the beam feed",
        "A laser line projected onto a part keeps its focus on the part's surface, but there \
         the surface rises or falls faster than the machine's Z axis can follow while the head \
         moves at the burn feed. The beam feed is never lowered (with dynamic power a lower \
         feed burns more), so the focus is held above the surface there, never below it where the surface is \
         sampled (every half spot along the curve). The \
         message gives the first place, the count, the most lift, the steepest slope and the \
         fastest feed that would follow it. As an info: the machine's Z feed is not known.",
        "Lower the burn feed to the one the message gives (and the power with it, for the same \
         burn). Within the focus tolerance the line is burnt; beyond it the operation is \
         refused (`focus_error`).",
    ),
    e(
        "focus_error",
        "Line would be burnt out of focus",
        "The focus of a laser line projected onto a part would lie further from the part's \
         surface than the operation's focus tolerance: on a slope the machine's Z axis cannot \
         follow at the beam feed, or on a step or ridge of the surface. The verifier blocks such \
         a program (D159), so the operation is refused before it is posted. The message gives \
         the first place, the count, the most and the cause.",
        "On a slope: give the machine a faster Z axis, or lower the burn feed (and the power \
         with it, for the same burn). On a step: raise `onto.focus_tolerance` if the laser's \
         depth of focus allows it, or leave that stretch out of the drawing.",
    ),
    e(
        "crossing_curves",
        "Shapes in the drawing overlap",
        "Closed curves of the drawing cross or touch (two shapes that overlap, or one curve that \
         crosses itself), so they bound no area with an inside and an outside. Text in a joined \
         script font turned into paths does this: neighbouring letters overlap. Regions, and \
         the whole drawing, are read from every closed curve, so one such place stops them. The \
         message names them as contours, numbered from 1 as the app numbers them (a job file \
         lists them as curves, counted from 0), and the places.",
        "Join the shapes in the drawing program (Inkscape: Path > Union) and import the drawing \
         again. Or select only the curves the operation needs and leave out the ones named.",
    ),
    e(
        "select_outer_curves",
        "The outer contour can be selected alone",
        "The regions the operation selects have outer curves that the overlapping shapes do \
         not touch. With those curves selected in place of the regions the operation plans, \
         and leaves out everything inside them: a profile no longer cuts around the shapes \
         inside, a pocket or a fill runs over them.",
        "If the outer contour alone is what you want, select the contours the message names (the \
         desktop app offers the change and shows it first; in a job file they are the curves \
         at the message's place, counted from 0). Otherwise correct the drawing.",
    ),
    e(
        "off_part",
        "Passes beyond the part",
        "Stretches of the passes have no part beneath the cutter; there the cutter runs at the \
         bottom height.",
        "Limit the region to the part, or check the bottom height.",
    ),
    e(
        "shank_lift",
        "Shank keeps the cutter off the part",
        "Where the part is deeper than the flute length, or the space beside the cutter is \
         narrower than the shank, the finishing pass lifts the tool so that the shank does not \
         touch the part; the flutes leave the surface there uncut. The first place is marked.",
        "Use a tool with longer flutes or a slimmer shank (a reduced-neck cutter) for that area.",
    ),
    e(
        "holder_lift",
        "Holder keeps the cutter off the part",
        "Where the part rises above the tip by more than the stickout, the finishing pass lifts \
         the tool so that the holder does not touch the part; the flutes leave the surface there \
         uncut. The first place is marked.",
        "Clamp the tool with a longer stickout or use a slimmer holder for that area.",
    ),
    e(
        "held_at_bottom",
        "Held at the bottom height",
        "Where the part lies lower than the operation's bottom height, the tool tip rides on the \
         bottom height instead.",
        "Lower the bottom height if those areas should be finished too.",
    ),
    e(
        "keep_down_retracts",
        "Retracts despite keep-down",
        "With keep-down linking, the tool still retracts to the safe height between some cuts: the \
         operation offers no link there, the cuts lie farther apart than three tool diameters, \
         the link would dip below both cuts, or it would descend more steeply than the entry \
         allows.",
        "Nothing to do: these retracts are safe. Keep-down links only raster finishing and \
         waterline cuts that lie close together.",
    ),
    e(
        "kind_change_dropped",
        "Removed with the change of kind",
        "The operation's kind was changed, and a field the new kind does not read (an entry, a \
         lead, an allowance, a step down, …) was removed with the old kind, as if it had never \
         been set; the message names it.",
        "Nothing to do. Undo brings the old kind back with the field.",
    ),
    e(
        "helix_plunged",
        "A plunge where the helix did not fit",
        "The operation enters with a helix that may fall back to a plunge (the helix a new pocket \
         or roughing starts with). Where an area's first cut had less room than the helix's \
         width, twice its radius, the tool plunged there instead; the message names the place \
         and the room.",
        "Nothing to do if the tool may plunge there. For a gentler entry, choose a smaller helix \
         radius or a ramp.",
    ),
    e(
        "keep_down_material",
        "Keep-down rapids over the stock box",
        "The setup uses minimum retracts, but its material could not be modelled (the message \
         says why: usually a stock too large for the grid even at its coarsest cells), so every \
         low rapid keeps its clearance from the top of the stock instead of from the material \
         that is left.",
        "Nothing to do: these rapids are safe, only higher than they could be. Where the grid is \
         too large, a smaller stock or larger tools make it fit.",
    ),
    e(
        "minimum_retracts",
        "Minimum retracts",
        "With minimum retracts, the tool lifts between cuts only as high as the material and \
         fixtures in between need plus the keep-down clearance; the note counts these low lifts \
         and any full retracts to the safe height.",
        "Nothing to do: the oracle checks every low rapid against the material it passes.",
    ),
    e(
        "keep_down_withheld",
        "No keep-down link offered",
        "Raster finishing or waterline offers no link between some pairs of cuts: they lie \
         farther apart than three tool diameters, the way between them leaves the boundary or \
         the part, the surface between them lies below both (beside a steep wall), or the link \
         would descend by more than one waterline level. The tool retracts there.",
        "Nothing to do: these retracts are safe.",
    ),
    e(
        "keep_down_untraced",
        "Keep-down links not traced",
        "The links along the part's surface could not all be worked out (too many cutter \
         locations, or a tool the surface cannot be built for), so the tool retracts between \
         those cuts.",
        "Use a coarser stepover or a smaller boundary, or check the tool's holder.",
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
        "Beyond the machine's travel",
        "A move reaches past an axis's travel from the setup's work origin, or turns a rotary \
         axis past its range: the machine would run into its limits.",
        "Move the part or the work origin, use a smaller stock, check the machine's travel, or \
         choose index angles within the rotary axis's range.",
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
        "start_unknown",
        "Move from an unknown start position",
        "A move begins before the program has set X, Y and Z. Where the machine stands when a \
         file starts is not known, so the path of this move cannot be checked.",
        "Start the file with a retract to the safe height (Z alone), then position X and Y at \
         that height, before any descent or cut.",
    ),
    e(
        "beam_on_rapid",
        "Laser on during a rapid",
        "A rapid move runs while the laser beam is on (M3 or M4 with S above 0), so it would burn \
         a line where nothing is drawn.",
        "Turn the beam off with S0 or M5 before every rapid.",
    ),
    e(
        "beam_on_at_end",
        "Laser on at the end",
        "The program, or one of its files, ends with the laser beam still on.",
        "End with M5 (or S0) before M2/M30 and before the end of each file.",
    ),
    e(
        "power_limit",
        "Laser power out of range",
        "A commanded laser power (S divided by the machine's S value of full power) lies outside \
         the range of the machine or of the laser head, or no S value the controller is written \
         with lies inside it.",
        "Choose a power within both ranges, or correct the machine's `laser.s_full` or the \
         laser's power range.",
    ),
    e(
        "head_contact",
        "Laser head hits the part",
        "The laser head, its focus distance above the focus, would reach into the part on this \
         move.",
        "Raise the focus height or the rapid height, or check the laser's focus distance.",
    ),
    e(
        "burn_outside",
        "Laser burns off the drawing",
        "A move with the beam on runs farther from the drawing than the track tolerance.",
        "Check the drawing, its placement and the operation; the burn must follow the drawn \
         lines or stay inside the filled regions.",
    ),
    e(
        "focus_off_surface",
        "Laser out of focus on the part",
        "A laser line projected onto a part burns with its focus farther from the part's surface \
         than the operation's focus tolerance, or where no surface of the part lies under it.",
        "Check the operation's focus tolerance against the laser's depth of focus, and the \
         part it is projected onto; on steep slopes the Z axis may not follow at the burning \
         feed, so lower the feed or use a larger tolerance.",
    ),
    e(
        "unburnt",
        "Parts of the drawing not burnt",
        "Some drawn lines or filled areas are never reached by the burning beam.",
        "Check the operation's selection and its fill spacing against the spot size.",
    ),
    e(
        "engagement_over_target",
        "Tool engagement above the operation's target",
        "The tool cuts with more of its edge in the material than the operation's engagement \
         target, by more than 5°; the place of the largest engagement is marked. Ramps and \
         helices are not compared.",
        "Reduce the step-over, or use an entry and corner strategy that keeps the engagement \
         down; a slot always cuts at full width.",
    ),
    e(
        "rapid_clearance",
        "Rapid below the safe height",
        "A rapid move across the part runs below the safe height, or a rapid descent stops less \
         than 1 mm above the stock. On a setup held on a rotary axis the safe height is the \
         clearance cylinder: a rapid that turns the axis, or crosses the part, with the tool \
         inside it is reported at its line.",
        "Raise Safe Z in the setup's clearance (the cylinder's safe radius on a rotary setup), \
         or check the operation's top height.",
    ),
    e(
        "shank_contact",
        "Shank in the material",
        "The tool cuts deeper than its flute length, so its shank would rub the material.",
        "Use a tool with longer flutes, or reduce the depth.",
    ),
    e(
        "holder_contact",
        "Tool holder hits the work",
        "The tool holder, or the stack above it, touches the stock or the part: the tool sticks \
         out too little for this cut.",
        "Use a tool with more stickout or a slimmer holder, or cut this region from another \
         index.",
    ),
    e(
        "fixture_contact",
        "Tool hits a clamp",
        "The cutter, or the shank above it, touches a clamp or another fixture, or the body of a \
         rotary unit mounted on the table.",
        "Keep the toolpath away from the fixture (a smaller region, tabs) or move the fixture, and \
         check where it is placed.",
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
        "The cutter removes material of the finished part, more than 0.01 mm deep: the part would \
         be damaged.",
        "Show the place, then check the operation's bottom height and allowances, the tool's \
         diameter, and where the part sits in the stock.",
    ),
    e(
        "arc_tolerance",
        "Controller arc tolerance too coarse",
        "The controller cuts arcs as short straight lines that may stray from the arc by its arc \
         tolerance, and the machine states none or one above the 0.01 mm gouge limit: a wall could \
         be cut into.",
        "Set the controller's arc tolerance and the machine's `controller.arc_tolerance_mm` to \
         0.01 mm or less.",
    ),
    e(
        "part_not_closed",
        "Part mesh has holes",
        "The part's mesh is not closed, so inside and outside cannot be told apart and gouges \
         cannot be checked.",
        "Repair the mesh (close its holes) in the program that made it and import it again.",
    ),
    e(
        "part_not_held",
        "Part cut free despite tabs",
        "A part beside a profile tab is no longer joined to the stock at the tab's top when the \
         program ends: the tabs leave no bridge, so the part comes loose and can be thrown at the \
         tool.",
        "Make the tabs wider than the tool, move them off corners, or add tabs, and check that no \
         other cut runs through them.",
    ),
    e(
        "unexpected_leftover",
        "Material left over",
        "After the program, material stays above the finished part (plus its allowance) by more \
         than the leftover tolerance; the place is marked.",
        "Look for corners and slots the tool is too large for, and check the step-over and the \
         selection; add an operation with a smaller tool if needed.",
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
        "Material stays inside a region the job marks as ignored; it is listed, not counted as a \
         problem.",
        "Nothing to do if the region is meant to be ignored.",
    ),
    e(
        "scrap",
        "Scrap cut off the part",
        "A cut through the stock separates this material from the part, as the frame around a \
         part cut out of a plate or the slug of a hole; it is listed with its area and not \
         counted against the coverage.",
        "Nothing to do if the part is meant to be cut out; if the material should stay on the \
         part, check where the cut goes through the stock.",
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
        "E-ARC-OFFPLANE",
        "Arc offset off its plane",
        "The arc has a centre offset along the axis normal to its plane (K with G17, J with \
         G18, I with G19); the controller refuses the program.",
        "Remove the offset word, or select the plane the arc lies in.",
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
        "G20/G21 changes the units after motion has started, or while a feed (F) is set. \
         Controllers differ on whether a set feed converts to the new units, so the feed the \
         machine uses cannot be known.",
        "Set the units once, before the first move and before any F; after a change, state F \
         again on a later line.",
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
        "Lines with words follow M2/M30 or the closing `%`. They were never verified, and a sender \
         that keeps streaming sends them to the machine.",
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
        "W-LASERM3",
        "Laser with constant power (M3)",
        "In laser mode M3 keeps the beam at full commanded power while the machine stands still \
         or slows down, which burns holes and dark corners.",
        "Use M4 (dynamic power), which scales the power with the actual speed.",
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
